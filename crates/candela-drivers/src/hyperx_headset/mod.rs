//! HyperX Cloud wireless headsets: the battery, charging, the microphone and
//! whether the headset is connected, and the headset's own settings (sidetone,
//! auto-off, voice prompts, the microphone's mute, the noise gate and the Cloud
//! III S Wireless' equaliser). Candela drives no lighting on them.
//!
//! **Experimental**, untested on real hardware. Ported from HyperHeadset
//! (<https://github.com/LennardKittner/HyperHeadset>, commit
//! 45757661fdd7bfcd53601f4ca347c5cf7b505a9d, whose README lists every headset here
//! as supported): `src/devices/mod.rs` (the status round, its order and waits,
//! late replies, the reports a headset sends on its own, the Windows fallback to
//! feature reports) and the model files `src/devices/cloud_ii_wireless.rs`,
//! `cloud_ii_wireless_dts.rs`, `cloud_ii_core_wireless.rs`,
//! `cloud_iii_wireless.rs`, `cloud_iii_s_wireless.rs`, `cloud_alpha_wireless.rs`
//! and `cloud_flight_wireless.rs` (see [`protocol`] and [`models`]). Not its tray,
//! command line, Bluetooth or equaliser presets. HyperHeadset's licence:
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2023 Lennard Kittner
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
//! # What goes out
//!
//! - Status rounds: the queries of [`Line::queries`], each followed by its
//!   reply, as HyperHeadset's `active_refresh_state` sends them: when the headset
//!   is opened, every three minutes while it is there (as HyperHeadset's tray:
//!   "querying the device too frequently can lead to instability"), when it comes
//!   back, after a setting went out, and when the user opens its settings. While
//!   it is away, one query every 30 seconds asks whether it is back.
//! - The settings of [`Line::settings`], only when the user changes them: the
//!   headset keeps them itself (HyperHeadset reads them back and never sends them
//!   again on its own), so they are `on_device` options. A change goes out once
//!   it has stood for half a second, with its last value, one message per
//!   setting (one per equaliser band, 3 ms apart, as NGENUITY sends them).
//! - Nothing else: no save, reset, pairing, identity key, radio or firmware
//!   message, and no setting HyperHeadset doesn't show working. Every packet
//!   passes [`protocol::allowed`] right before the only write
//!   ([`Port::send`]). Candela gives nothing back when it stops: the headset
//!   keeps the user's settings, as with HyperHeadset.
//!
//! # The headset comes and goes
//!
//! The dongle stays plugged in while the headset is switched off or out of
//! range. A status reply saying so, or a dongle that doesn't answer the first
//! query of a round, means the headset is away: its battery and settings read as
//! unknown, and a change the user makes waits for it (`set_option` says so).
//! When a report or a probe says it is back, a status round reads it all again
//! and the waiting changes go out.

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_lamparray::descriptor;
use crate::hid_util::{self, HidIo, classify};
use candela_core::device::Battery;
use candela_core::sensor::{SensorKind, SensorReading};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_AUDIO, OutputMode, Resend, Rgb, SleepLighting, ZoneInfo,
};
use hidapi::HidApi;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod models;
mod protocol;
#[cfg(test)]
mod tests;

use models::{Model, Setting};
use protocol::{Charge, Event, Line, Query, Write};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "hyperx_headset";

const SUPPORTED_ALL: [SupportedDevice; models::MODELS.len()] = supported();

/// The headsets' dongles, one entry per USB id pair ([`models::MODELS`]). Any HID
/// interface: HyperHeadset takes the first one, the headset's.
pub const SUPPORTED: &[SupportedDevice] = &SUPPORTED_ALL;

const fn supported() -> [SupportedDevice; models::MODELS.len()] {
    let mut out = [entry(&models::MODELS[0]); models::MODELS.len()];
    let mut i = 1;
    while i < out.len() {
        out[i] = entry(&models::MODELS[i]);
        i += 1;
    }
    out
}

const fn entry(m: &Model) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "HyperX",
        name: m.name,
        vid: m.vid,
        pid: Some(m.pid),
        interface: None,
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// How long a change must stand, untouched, before it goes out.
const SETTLE: Duration = Duration::from_millis(500);
/// The keepalive interval: the service calls [`Device::keepalive`] at half of it
/// while Candela drives the headset, which reads what the headset sent and sends
/// what is due. Nothing goes out unless something is due.
const TICK: Duration = Duration::from_millis(500);
/// A status round this often while the headset is there: HyperHeadset's tray
/// asks at every 30th pass of its loop, which waits up to 5 s ("only actively
/// queried every 3min").
const STATUS_EVERY: Duration = Duration::from_secs(180);
/// While the headset is away, whether it is back is asked this often with one
/// query (Candela's choice: HyperHeadset asks at its next round, and reads the
/// headset again when it reports that it is back, as Candela does too).
const PROBE_EVERY: Duration = Duration::from_secs(30);
/// A headset that says it is connected this soon after a round answered that round
/// late: it isn't read again, or each late reply would bring the next round.
const LATE_REPLY: Duration = Duration::from_secs(5);
/// The most reports read at once (`drain_updates`).
const MAX_REPORTS: usize = 64;
/// Reads for late replies after a round (`MAX_LATE_READS`).
const MAX_LATE_READS: usize = 8;

/// What `set_option` answers while the headset is away; the value is kept.
const AWAY: &str = "The headset is off or out of range: Candela sends this when it is back";
/// What `set_option` answers while Candela doesn't drive the headset; the value
/// is kept.
const PAUSED: &str =
    "Candela doesn't drive this headset now (paused): it sends this when it drives it again";

const NOTE_SETTINGS: &str = "Candela drives no lighting on this headset. It shows the battery and \
    the headset's status, and changes the headset's settings only when you change them (the headset \
    keeps them).";
const NOTE_STATUS: &str = "Candela drives no lighting on this headset and changes none of its \
    settings: it shows the battery and the headset's status.";
/// The note of a device a rule opened ([`Port::settings`] off).
const NOTE_RULE: &str = "Opened by a device rule: Candela offers and changes none of its settings.";
const NOTE_NGENUITY: &str = "HyperX NGENUITY asks the headset too: while it runs, the two take \
    each other's replies. Close it to use Candela.";

/// The option keys, as other headsets' drivers name them.
const KEY_SIDETONE: &str = "sidetone";
const KEY_LEVEL: &str = "sidetone_level";
const KEY_AUTO_OFF: &str = "auto_off";
const KEY_MIC_MUTE: &str = "mic_mute";
const KEY_VOICE: &str = "voice_prompts";
const KEY_NOISE_GATE: &str = "noise_gate";
const KEY_BANDS: [&str; protocol::EQ_BANDS as usize] = [
    "eq_band_1",
    "eq_band_2",
    "eq_band_3",
    "eq_band_4",
    "eq_band_5",
    "eq_band_6",
    "eq_band_7",
    "eq_band_8",
    "eq_band_9",
    "eq_band_10",
];
const BAND_LABELS: [&str; protocol::EQ_BANDS as usize] = [
    "Equaliser 32 Hz",
    "Equaliser 64 Hz",
    "Equaliser 125 Hz",
    "Equaliser 250 Hz",
    "Equaliser 500 Hz",
    "Equaliser 1 kHz",
    "Equaliser 2 kHz",
    "Equaliser 4 kHz",
    "Equaliser 8 kHz",
    "Equaliser 16 kHz",
];

/// Pauses between messages and how long replies may take.
#[derive(Clone, Copy, Debug)]
struct Timing {
    /// After a message, before its reply is read (`RESPONSE_DELAY`).
    reply_delay: Duration,
    /// The longest wait for the first report after a query.
    reply_wait: Duration,
    /// The wait for each late reply after a round (`LATE_REPLY_TIME_OUT`).
    late_wait: Duration,
    /// Between two settings.
    gap: Duration,
    /// Between two equaliser bands (NGENUITY's pace, `cloud_iii_s_wireless.rs`).
    eq_gap: Duration,
}

impl Timing {
    const REAL: Timing = Timing {
        reply_delay: Duration::from_millis(50),
        reply_wait: Duration::from_secs(1),
        late_wait: Duration::from_millis(200),
        gap: Duration::from_millis(50),
        eq_gap: Duration::from_millis(3),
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

/// Time source for the debounce and the rounds; tests swap in a manual clock.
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

/// Windows refuses output reports on dongles that take these packets only as
/// feature reports: `WriteFile` fails with ERROR_INVALID_FUNCTION
/// (`write_hid_report`, from HyperHeadset's pull request 20).
fn write_refused(msg: &str) -> bool {
    cfg!(windows) && (msg.contains("Incorrect function") || msg.contains("(0x00000001)"))
}

/// The HID handle and the allow-list in front of it.
struct Port<I: HidIo> {
    io: I,
    line: Line,
    /// Whether settings are offered and written: not on a device a rule opened
    /// ([`own_ids`]), a variant nobody checked.
    settings: bool,
}

impl<I: HidIo> Port<I> {
    /// The only write: `bytes` must pass the line's allow-list right before it
    /// goes out, and be a query unless settings may be written.
    fn send(&mut self, bytes: &[u8]) -> DeviceResult<()> {
        let message = protocol::allowed(self.line, bytes)
            .map_err(|why| DeviceError::Protocol(format!("Candela refused to send it: {why}")))?;
        if !self.settings && matches!(message, protocol::Message::Write(_)) {
            return Err(DeviceError::Protocol(format!(
                "Candela refused to send it: {message} to a device a rule opened"
            )));
        }
        if self.line.asks_input_first() {
            // As the source: whether it answers doesn't matter (the Cloud Flight S
            // doesn't).
            let mut buf = [0u8; 64];
            buf[0] = 0x06;
            let _ = self.io.get_input_report(&mut buf);
        }
        match self.io.write(bytes).map_err(classify) {
            Ok(_) => Ok(()),
            Err(DeviceError::Io(msg)) if write_refused(&msg) => self
                .io
                .send_feature_report(bytes)
                .map_err(|_| DeviceError::Io(msg)),
            Err(e) => Err(e),
        }
    }

    /// One report, waiting at most `wait`; `None` if none came.
    fn read(&mut self, wait: Duration) -> DeviceResult<Option<Vec<u8>>> {
        let mut buf = vec![0u8; protocol::READ_LEN];
        match self
            .io
            .read_timeout(&mut buf, millis(wait))
            .map_err(classify)
        {
            Ok(n) => {
                buf.truncate(n.min(protocol::READ_LEN));
                Ok(Some(buf))
            }
            Err(DeviceError::Timeout) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// Where the headset was found.
struct Meta {
    id: String,
    location: String,
    serial: Option<String>,
}

/// What the headset last reported.
#[derive(Clone, Debug, Default)]
struct Status {
    battery: Option<u8>,
    charge: Option<Charge>,
    muted: Option<bool>,
    mic: Option<bool>,
    /// Its settings as it reported them, in the options' form (the auto-off in
    /// minutes).
    read: BTreeMap<Setting, Value>,
}

/// One HyperX headset behind its dongle.
pub struct HyperxHeadset<I: HidIo> {
    port: Port<I>,
    model: &'static Model,
    info: DeviceInfo,
    timing: Timing,
    clock: Clock,
    /// Candela drives the headset (started and not stopped).
    started: bool,
    /// The headset answers: it is on and in range.
    here: bool,
    status: Status,
    /// The user's changes that wait to go out, and when each was made.
    pending: BTreeMap<Setting, (Value, Instant)>,
    /// What Candela last sent, while the headset stayed.
    sent: BTreeMap<Setting, Value>,
    /// When the next round (or, while the headset is away, the next probe) is due.
    next_round: Instant,
    /// When the last round ended.
    read_at: Instant,
}

impl<I: HidIo> HyperxHeadset<I> {
    /// Opens the headset behind `port` and reads it.
    fn connect(
        port: Port<I>,
        model: &'static Model,
        meta: Meta,
        timing: Timing,
        clock: Clock,
    ) -> DeviceResult<Self> {
        let info = DeviceInfo {
            id: meta.id,
            name: format!("HyperX {}", model.name),
            vendor: "HyperX".into(),
            kind: DeviceKind::Headset,
            driver: DRIVER.into(),
            location: meta.location,
            serial: meta.serial,
            firmware: None,
            product: None,
        };
        let now = clock.now();
        let mut d = Self {
            port,
            model,
            info,
            timing,
            clock,
            started: false,
            here: false,
            status: Status::default(),
            pending: BTreeMap::new(),
            sent: BTreeMap::new(),
            next_round: now,
            read_at: now,
        };
        d.round()?;
        Ok(d)
    }

    fn line(&self) -> Line {
        self.model.line
    }

    /// Reads the reports that came in: the first read waits up to `wait`, the
    /// others take only what is there already. How many came, and what they say.
    fn drain(&mut self, wait: Duration) -> DeviceResult<(usize, Vec<Event>)> {
        let mut events = Vec::new();
        let mut wait = wait;
        let mut n = 0;
        while n < MAX_REPORTS {
            let report = match self.port.read(wait) {
                Ok(Some(r)) => r,
                Ok(None) => break,
                // As the source: what was read counts; the next read reports it.
                Err(_) if n > 0 => break,
                Err(e) => return Err(e),
            };
            n += 1;
            events.extend(self.line().parse(&report));
            wait = Duration::ZERO;
        }
        Ok((n, events))
    }

    /// Sends one query and reads what came back: its reply, and whatever else the
    /// headset sent meanwhile (replies needn't answer the latest query).
    fn ask(&mut self, q: Query) -> DeviceResult<(usize, Vec<Event>)> {
        let packet = self.line().query(q).ok_or_else(|| {
            DeviceError::Protocol(format!("the {:?} line has no query {q:?}", self.line()))
        })?;
        self.port.send(&packet)?;
        pause(self.timing.reply_delay);
        self.drain(self.timing.reply_wait)
    }

    /// Takes what reports said into the status; returns what they said about the
    /// connection, if anything.
    fn take(&mut self, events: &[Event]) -> Option<bool> {
        let mut link = None;
        for e in events {
            let (setting, value) = match *e {
                Event::Connected(c) => {
                    link = Some(c);
                    continue;
                }
                Event::Battery(p) => {
                    self.status.battery = Some(p.min(100));
                    continue;
                }
                Event::Charging(c) => {
                    self.status.charge = Some(c);
                    continue;
                }
                Event::MicConnected(m) => {
                    self.status.mic = Some(m);
                    continue;
                }
                Event::Muted(m) => {
                    self.status.muted = Some(m);
                    (Setting::MicMute, Value::from(m))
                }
                Event::AutoOff(m) => (Setting::AutoOff, Value::from(m)),
                Event::Sidetone(b) => (Setting::Sidetone, Value::from(b)),
                Event::SidetoneLevel(l) => (Setting::SidetoneLevel, Value::from(l)),
                Event::VoicePrompts(b) => (Setting::VoicePrompts, Value::from(b)),
                Event::NoiseGate(b) => (Setting::NoiseGate, Value::from(b)),
            };
            self.status.read.insert(setting, value);
        }
        link
    }

    /// The headset went away: what it reported is unknown now. The user's
    /// changes wait for it.
    fn went_away(&mut self) {
        if self.here {
            tracing::info!("{}: the headset is off or out of range", self.info.name);
        }
        self.here = false;
        self.status = Status::default();
        self.sent.clear();
        self.next_round = self.clock.now() + PROBE_EVERY;
    }

    /// The headset is back: a round reads it all at the next chance.
    fn came_back(&mut self) {
        tracing::info!("{}: the headset is back", self.info.name);
        self.here = true;
        self.next_round = self.clock.now();
    }

    /// A status round (`active_refresh_state`): the line's queries in order, each
    /// waiting up to a second for a report. It ends early when a report says the
    /// headset is away (as the source), when the first query gets no report at
    /// all (the headset is away: the source asks on, and ends with "no
    /// response"), and when two queries in a row get none (Candela's guard: the
    /// service's thread for the headset waits meanwhile).
    fn round(&mut self) -> DeviceResult<()> {
        let mut present = true;
        let mut silent = 0;
        for (i, &q) in self.line().queries().iter().enumerate() {
            let (reports, events) = self.ask(q)?;
            if self.take(&events) == Some(false) {
                present = false;
                break;
            }
            silent = if reports == 0 { silent + 1 } else { 0 };
            if silent > 0 && i == 0 {
                present = false;
                break;
            }
            if silent >= 2 {
                break;
            }
        }
        if present {
            // Replies still on their way: read until the headset goes quiet.
            for _ in 0..MAX_LATE_READS {
                let (n, events) = self.drain(self.timing.late_wait)?;
                if self.take(&events) == Some(false) {
                    present = false;
                    break;
                }
                if n == 0 {
                    break;
                }
            }
        }
        if present {
            if !self.here {
                tracing::debug!("{}: the headset answers", self.info.name);
            }
            self.here = true;
            self.read_at = self.clock.now();
            self.next_round = self.read_at + STATUS_EVERY;
        } else {
            self.went_away();
        }
        Ok(())
    }

    /// Asks a headset that went away whether it is back, and reads it all if so.
    fn probe(&mut self) -> DeviceResult<()> {
        let (_, events) = self.ask(self.line().probe())?;
        let back = match self.take(&events) {
            Some(link) => link,
            // A line without a status reply: an answer at all says it is there.
            None => !self.line().reports_status() && !events.is_empty(),
        };
        if back {
            self.came_back();
            self.round()
        } else {
            self.next_round = self.clock.now() + PROBE_EVERY;
            Ok(())
        }
    }

    /// Takes the reports the headset sent on its own (its buttons, its battery,
    /// coming and going), without asking (`passive_refresh_state`).
    fn listen(&mut self) -> DeviceResult<()> {
        let (_, events) = self.drain(Duration::ZERO)?;
        match self.take(&events) {
            Some(false) if self.here => self.went_away(),
            Some(true) if !self.here => self.came_back(),
            // The source reads a headset that says it is connected again: it may
            // just have been switched on.
            Some(true) if self.clock.now() >= self.read_at + LATE_REPLY => {
                self.next_round = self.clock.now()
            }
            None if !self.here && !self.line().reports_status() && !events.is_empty() => {
                self.came_back()
            }
            _ => {}
        }
        Ok(())
    }

    /// The setting a user's value is for, in the form the protocol takes.
    fn write_of(&self, s: Setting, value: &Value) -> DeviceResult<Write> {
        let bad = || DeviceError::Unsupported(format!("invalid value {value} for {s:?}"));
        let flag = || value.as_bool().ok_or_else(bad);
        Ok(match s {
            Setting::Sidetone => Write::Sidetone(flag()?),
            Setting::MicMute => Write::Mute(flag()?),
            Setting::VoicePrompts => Write::VoicePrompts(flag()?),
            Setting::NoiseGate => Write::NoiseGate(flag()?),
            Setting::SidetoneLevel => {
                Write::SidetoneLevel(value.as_f64().ok_or_else(bad)?.round() as i16)
            }
            Setting::AutoOff => Write::AutoOff(
                value
                    .as_u64()
                    .and_then(|m| u8::try_from(m).ok())
                    .ok_or_else(bad)?,
            ),
            Setting::EqBand(band) => Write::EqBand {
                band,
                centi_db: (value.as_f64().ok_or_else(bad)? * 100.0).round() as i16,
            },
        })
    }

    /// Sends the user's changes that have stood for [`SETTLE`], each once with
    /// its last value, and reads the headset again after them, as the source does
    /// after every setting. Whether anything went out.
    fn flush(&mut self) -> DeviceResult<bool> {
        if !self.here || !self.started || self.pending.is_empty() {
            return Ok(false);
        }
        let now = self.clock.now();
        let due: Vec<Setting> = self
            .pending
            .iter()
            .filter(|(_, (_, at))| now >= *at + SETTLE)
            .map(|(&s, _)| s)
            .collect();
        let mut last: Option<Setting> = None;
        for s in due {
            let Some((value, _)) = self.pending.remove(&s) else {
                continue;
            };
            let w = self.write_of(s, &value)?;
            let packet = self.line().write(w).ok_or_else(|| {
                DeviceError::Unsupported(format!("{w:?} isn't offered on this headset"))
            })?;
            let eq = matches!(s, Setting::EqBand(_));
            if let Some(prev) = last {
                let both_eq = eq && matches!(prev, Setting::EqBand(_));
                pause(if both_eq {
                    self.timing.eq_gap
                } else {
                    self.timing.gap
                });
            }
            self.port.send(&packet)?;
            tracing::debug!("{}: {w:?} sent", self.info.name);
            // Until the headset reports it again, what was sent is what it has.
            self.status.read.remove(&s);
            self.sent.insert(s, value);
            last = Some(s);
        }
        if last.is_none() {
            return Ok(false);
        }
        pause(self.timing.reply_delay);
        self.round()?;
        Ok(true)
    }

    /// The periodic work: what the headset sent, a probe while it is away, a
    /// round when one is due, and the user's settled changes.
    fn tick(&mut self) -> DeviceResult<()> {
        self.listen()?;
        if !self.here {
            if self.clock.now() >= self.next_round {
                self.probe()?;
            }
            if !self.here {
                return Ok(());
            }
        }
        if self.clock.now() >= self.next_round {
            self.round()?;
        }
        self.flush()?;
        Ok(())
    }

    /// The value an option shows: the user's change that waits, else what the
    /// headset reported, else what Candela last sent; unknown while the headset
    /// is away.
    fn shown(&self, s: Setting) -> Option<Value> {
        if !self.here {
            return None;
        }
        self.pending
            .get(&s)
            .map(|(v, _)| v.clone())
            .or_else(|| self.status.read.get(&s).cloned())
            .or_else(|| self.sent.get(&s).cloned())
    }

    /// One setting as an option of the Headset menu.
    fn option(&self, s: Setting) -> DeviceOption {
        let line = self.line();
        let shown = self.shown(s);
        let unread = if line.asks(s) {
            ""
        } else {
            " Candela can't read it from the headset: it shows what it last sent."
        };
        let o = match s {
            Setting::Sidetone => DeviceOption::boolean(
                KEY_SIDETONE,
                "Sidetone",
                format!(
                    "Plays your microphone in the headset, so you hear your own voice.{unread}"
                ),
                false,
                false,
            ),
            Setting::SidetoneLevel => {
                let (lo, hi) = line.level_range().unwrap_or((0, 100));
                let mid = f64::from((lo + hi) / 2);
                let o = DeviceOption::number(
                    KEY_LEVEL,
                    "Sidetone level",
                    format!("How loud you hear your own voice.{unread}"),
                    (f64::from(lo), f64::from(hi), 1.0),
                    "",
                    mid,
                    mid,
                );
                let value = shown
                    .and_then(|v| v.as_f64())
                    .map(|v| Value::from(v.clamp(f64::from(lo), f64::from(hi)).round() as i64));
                return o.in_group(OPTION_GROUP_AUDIO).on_device(value);
            }
            Setting::AutoOff => {
                let now = shown.as_ref().and_then(Value::as_u64);
                let mut minutes: Vec<u64> =
                    line.auto_off_minutes().into_iter().map(u64::from).collect();
                if let Some(m) = now.filter(|m| !minutes.contains(m)) {
                    minutes.push(m);
                    minutes.sort_unstable();
                }
                let labels: Vec<String> = minutes.iter().map(|&m| minutes_label(m)).collect();
                let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
                let default = minutes_label(20);
                let o = DeviceOption::choice(
                    KEY_AUTO_OFF,
                    "Auto power-off",
                    "Switches the headset off after this long without sound.",
                    &refs,
                    &default,
                    &default,
                );
                return o
                    .in_group(OPTION_GROUP_AUDIO)
                    .on_device(now.map(|m| Value::from(minutes_label(m))));
            }
            Setting::MicMute => DeviceOption::boolean(
                KEY_MIC_MUTE,
                "Microphone muted",
                "Mutes the microphone, as its button does.",
                false,
                false,
            ),
            Setting::VoicePrompts => DeviceOption::boolean(
                KEY_VOICE,
                "Voice prompts",
                "The voice in the headset that tells power, connection and battery.",
                true,
                true,
            ),
            Setting::NoiseGate => DeviceOption::boolean(
                KEY_NOISE_GATE,
                "Noise gate",
                "Mutes the microphone between words, so quiet background noise isn't sent.",
                false,
                false,
            ),
            Setting::EqBand(b) => DeviceOption::number(
                KEY_BANDS[usize::from(b)],
                BAND_LABELS[usize::from(b)],
                format!("One band of the headset's equaliser, in dB.{unread}"),
                (-12.0, 12.0, 1.0),
                "dB",
                0.0,
                0.0,
            ),
        };
        o.in_group(OPTION_GROUP_AUDIO).on_device(shown)
    }

    /// The setting an option key names, if this headset offers it.
    fn setting_of(&self, key: &str) -> Option<Setting> {
        let s = match key {
            KEY_SIDETONE => Setting::Sidetone,
            KEY_LEVEL => Setting::SidetoneLevel,
            KEY_AUTO_OFF => Setting::AutoOff,
            KEY_MIC_MUTE => Setting::MicMute,
            KEY_VOICE => Setting::VoicePrompts,
            KEY_NOISE_GATE => Setting::NoiseGate,
            _ => Setting::EqBand(KEY_BANDS.iter().position(|&k| k == key)? as u8),
        };
        self.settings().contains(&s).then_some(s)
    }

    /// The settings it offers: its line's, none on a device a rule opened.
    fn settings(&self) -> Vec<Setting> {
        if self.port.settings { self.line().settings() } else { Vec::new() }
    }
}

/// "Never", "5 minutes".
fn minutes_label(m: u64) -> String {
    match m {
        0 => "Never".into(),
        1 => "1 minute".into(),
        m => format!("{m} minutes"),
    }
}

/// The minutes a [`minutes_label`] stands for.
fn label_minutes(label: &str) -> Option<u64> {
    if label == "Never" {
        return Some(0);
    }
    label.split(' ').next()?.parse().ok()
}

impl<I: HidIo> Device for HyperxHeadset<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }

    fn capabilities(&self) -> Capabilities {
        let line = self.line();
        let caps = Capabilities {
            output: OutputMode::EffectsOnly,
            keepalive_ms: None,
            notes: Vec::new(),
        }
        .with_keepalive(TICK)
        .with_note(if self.settings().is_empty() {
            NOTE_STATUS
        } else {
            NOTE_SETTINGS
        });
        let caps = if self.port.settings { caps } else { caps.with_note(NOTE_RULE) };
        let caps = if line == Line::CloudIIIS && cfg!(target_os = "linux") {
            caps.with_note(format!(
                "On Linux this dongle passes on nothing the headset reports (battery, \
                 connection, settings) unless the kernel's USB quirk for it is set: \
                 usbcore.quirks={:04x}:{:04x}:r, which Linux 7.2 and later know. See \
                 docs/linux-permissions.md.",
                self.model.vid, self.model.pid
            ))
        } else {
            caps
        };
        caps.with_note(NOTE_NGENUITY)
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.started = true;
        Ok(())
    }

    /// No lighting: nothing to show.
    fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
        Ok(())
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.tick()
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn options(&self) -> Vec<DeviceOption> {
        self.settings()
            .into_iter()
            .map(|s| self.option(s))
            .collect()
    }

    /// A change of the user's: kept, and sent once it has stood for half a
    /// second. While the headset is away or Candela is paused it waits, and the
    /// user is told so.
    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let s = self
            .setting_of(key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = self.option(s).check(value)?;
        let value = match s {
            Setting::AutoOff => {
                let m = value.as_str().and_then(label_minutes).ok_or_else(|| {
                    DeviceError::Unsupported(format!("invalid value {value} for {key}"))
                })?;
                Value::from(m)
            }
            Setting::SidetoneLevel => Value::from(value.as_f64().unwrap_or(0.0).round() as i64),
            Setting::EqBand(_) => {
                Value::from((value.as_f64().unwrap_or(0.0) * 100.0).round() / 100.0)
            }
            _ => value,
        };
        // The protocol must take it before it is kept.
        self.write_of(s, &value)
            .ok()
            .and_then(|w| self.line().write(w))
            .ok_or_else(|| DeviceError::Unsupported(format!("invalid value {value} for {key}")))?;
        self.pending.insert(s, (value, self.clock.now()));
        if !self.here {
            Err(DeviceError::Unsupported(AWAY.into()))
        } else if !self.started {
            Err(DeviceError::Unsupported(PAUSED.into()))
        } else {
            Ok(())
        }
    }

    /// Reads the headset again when the user opens its settings; asks whether it
    /// is back while it is away.
    fn refresh(&mut self) -> DeviceResult<()> {
        self.listen()?;
        if self.here {
            self.round()
        } else {
            self.probe()
        }
    }

    fn battery(&self) -> Option<Battery> {
        if !self.here {
            return None;
        }
        Some(Battery {
            percent: self.status.battery?,
            charging: self.status.charge == Some(Charge::Charging),
        })
    }

    /// Whether the headset is connected, and while it is, the microphone's mute
    /// and whether it is plugged in, as last reported (no I/O).
    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let reading = |suffix: &str, label: &str, on: bool| {
            SensorReading::new(
                format!("{}/{suffix}", self.info.id),
                self.info.name.clone(),
                SensorKind::Other,
                label,
                f64::from(u8::from(on)),
            )
        };
        let mut v = vec![reading("headset_connected", "Headset connected", self.here)];
        if self.here {
            if let Some(m) = self.status.muted {
                v.push(reading("mic_muted", "Microphone muted", m));
            }
            if let Some(c) = self.status.mic.filter(|_| self.line().reports_mic()) {
                v.push(reading("mic_connected", "Microphone connected", c));
            }
        }
        v
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none("Candela drives no lighting on this headset.")
    }

    /// Nothing to give back: the headset keeps the user's settings, as with
    /// HyperHeadset. Changes that still wait go out when Candela drives the
    /// headset again.
    fn stop(&mut self) -> DeviceResult<()> {
        self.started = false;
        Ok(())
    }
}

/// Whether a report descriptor declares `id` as an output or feature report.
fn declares_report(desc: &[u8], id: u8) -> bool {
    descriptor::parse(desc).is_ok_and(|fields| {
        fields.iter().any(|f| {
            f.report == id && matches!(f.kind, descriptor::Kind::Output | descriptor::Kind::Feature)
        })
    })
}

/// The collection to open. On Linux the matched interface is one hidraw node
/// with all its reports, and HyperHeadset takes the first one. On Windows each
/// top-level collection is a device of its own: the one whose report descriptor
/// declares the line's report is taken (read from the descriptors, where
/// HyperHeadset writes a query to each in turn), else the matched one.
fn collection(api: &HidApi, info: &hidapi::DeviceInfo, line: Line) -> hidapi::DeviceInfo {
    if !cfg!(windows) {
        return info.clone();
    }
    let key = hid_util::physical_key(info);
    api.device_list()
        .filter(|i| {
            i.vendor_id() == info.vendor_id()
                && i.product_id() == info.product_id()
                && hid_util::physical_key(i) == key
                // Windows keeps keyboards and mice to itself.
                && !(i.usage_page() == 1 && matches!(i.usage(), 2 | 6))
        })
        .find(|i| {
            i.open_device(api).is_ok_and(|dev| {
                let mut desc = vec![0u8; 4096];
                dev.get_report_descriptor(&mut desc)
                    .is_ok_and(|n| declares_report(&desc[..n.min(desc.len())], line.report_id()))
            })
        })
        .cloned()
        .unwrap_or_else(|| info.clone())
}

/// Opens the headset behind `io`, as a boxed device; with `settings` unless a rule
/// opened it.
fn boxed<I: HidIo + 'static>(io: I, model: &'static Model, meta: Meta, settings: bool) -> Opened {
    let port = Port {
        io,
        line: model.line,
        settings,
    };
    match HyperxHeadset::connect(port, model, meta, Timing::REAL, Clock::default()) {
        Ok(d) => (Ok(Box::new(d)), Vec::new()),
        Err(e) => (Err(e.to_string()), Vec::new()),
    }
}

/// What [`open`] makes of a device with the real ids `vid`:`pid` that `entry`
/// matched, by its own checks before anything is opened: `None`, refused; else
/// whether settings are offered and written (`crate::rules`' table of drivers
/// with settings).
#[cfg(test)]
pub(crate) fn settings_for(vid: u16, pid: u16, entry: &SupportedDevice) -> Option<bool> {
    models::find(entry.vid, entry.pid.unwrap_or(pid))?;
    Some(own_ids(vid, pid, entry))
}

/// Opens one matched HID interface.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    // The entry's ids decide the model: a device rule opens a new id as the
    // headset it names.
    let pid = entry.pid.unwrap_or(info.product_id());
    let Some(model) = models::find(entry.vid, pid) else {
        return (
            Err(format!(
                "no HyperX headset with id {:04x}:{pid:04x}",
                entry.vid
            )),
            Vec::new(),
        );
    };
    let settings = own_ids(info.vendor_id(), info.product_id(), entry);
    let info = collection(api, info, model.line);
    let dev = match hid_util::open_device(api, &info) {
        Ok(d) => d,
        Err(e) => return (Err(e), Vec::new()),
    };
    let meta = Meta {
        id: hid_util::device_id(DRIVER, &info),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
    };
    if model.line.asks_input_first() {
        // Input reports on request, also on Windows.
        boxed(hid_util::with_input_reports(dev, &info), model, meta, settings)
    } else {
        boxed(dev, model, meta, settings)
    }
}

/// Whether a device with ids `vid`:`pid` is the one `entry` names: else a device
/// rule opened it as that headset, and it gets no settings.
fn own_ids(vid: u16, pid: u16, entry: &SupportedDevice) -> bool {
    (vid, pid) == (entry.vid, entry.pid.unwrap_or(pid))
}

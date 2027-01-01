//! The Void family (sections 4.8, 6.3, 7.10, 10.4): the headset's own reports C8
//! (host lighting and hand back), CB (colours as register and value pairs) and C9
//! (status and firmware requests), answered with input reports 64 and 66.
//!
//! Only the wireless models are asked for their status: the description shows
//! status reports on those alone (2.8), so the wired ones get no C9 at all and
//! their gate refuses it (question 22).
//!
//! From `corsair-headsets.md` ("headsets" below):
//!
//! - `C8 01 00` hands the headset to the computer, and its mute button stops
//!   muting the microphone (headsets 7.2). So Candela sends it only while the user
//!   chose Candela's colours (the `mode` option); by default the headset keeps its
//!   own lighting and gets no C8 at all (question 6 there).
//! - The boom's position is a status sensor, from status byte 2, bit 7 (headsets
//!   4.1, 10.2). Status reports come by themselves when it moves, so the reports
//!   waiting are read every second (no request goes out for that).
//! - A headset that connects again has its firmware read again (headsets 7.7), and
//!   gets host lighting and its colours again: it forgot both.
//! - Of the requests headsets 6.1 lists, `C9 65` (which mode) isn't sent: one
//!   source only, and this version has no use for the answer. The alert (`CA`)
//!   and the sidetone report (`FF`) never are.

use super::gate::{self, Gate, VOID_REGISTERS};
use super::headset;
use super::models::{Lights, Model};
use super::{
    Clock, FPS, Lamps, Meta, NOTE_NOTHING_SAVED, NOTE_SLEEP, Port, Timing, device_kind, zone_name,
};
use crate::hid_util::HidIo;
use candela_core::device::{Battery, Resend};
use candela_core::sleep::{self, SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceOption, DeviceResult, Rgb, SensorReading,
    ZoneInfo,
};
use serde_json::Value;
use std::time::{Duration, Instant};

/// Report ids (4.8).
const CONTROL: u8 = 0xC8;
const COLOURS: u8 = 0xCB;
const REQUEST: u8 = 0xC9;
const STATUS: u8 = 0x64;
const FIRMWARE: u8 = 0x66;

/// The status is asked for this often (7.10 step 3).
const STATUS_EVERY: Duration = Duration::from_secs(60);
/// How often the reports waiting are read, for the boom (headsets 10.1).
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// Unasked reports read at one look, at most.
const LOOK_MAX: usize = 16;
/// Host control goes out again before a frame when this long has passed since
/// the last time (7.10 step 2, 8.3).
const CONTROL_AGAIN: Duration = Duration::from_secs(1);
/// Input reports read while waiting for one answer (the headset sends status
/// reports unasked, 4.8).
const MAX_SKIPPED: usize = 16;
/// Input reports are 5 bytes (4.8); room for longer ones of other kinds.
const INPUT_MAX: usize = 64;

/// Battery byte 4 (10.4).
const NO_HEADSET: u8 = 0;
const FULL: u8 = 4;
const CHARGING: u8 = 5;
/// Connection byte 3 values that mean no headset is there (10.4): starting up,
/// connection lost, searching, not searching.
const NOT_CONNECTED: [u8; 4] = [0x26, 0x31, 0x33, 0x34];
/// How much too high the level reads while charging (10.4). As it never reads
/// above 100, a charging headset reads at most 46 % (question 21): at that cap its
/// level is 46 % or more, and how much more can't be told (see [`while_charging`]).
const CHARGING_OFFSET: u8 = 54;
/// The highest level the headset reads (10.4).
const LEVEL_CAP: u8 = 100;

/// The battery from status report 64 (10.4); `None` when no headset is
/// connected to the receiver.
pub(super) fn parse_status(report: &[u8]) -> Option<Battery> {
    if report.len() < 5 || report[0] != STATUS {
        return None;
    }
    let raw = (report[2] & 0x7F).min(100);
    let (connection, state) = (report[3], report[4]);
    if state == NO_HEADSET || NOT_CONNECTED.contains(&connection) {
        return None;
    }
    let percent = match state {
        FULL => 100,
        CHARGING => raw.saturating_sub(CHARGING_OFFSET),
        _ => raw,
    };
    Some(Battery {
        percent,
        charging: state == CHARGING,
    })
}

/// Whether status report 64 is of a charging headset whose level reads at its cap
/// (10.4): then it is [`CHARGING_OFFSET`] below that cap or higher.
pub(super) fn charging_at_cap(report: &[u8]) -> bool {
    report.len() >= 5 && report[0] == STATUS && report[4] == CHARGING && report[2] & 0x7F >= LEVEL_CAP
}

/// The battery shown for `read`, the one status report 64 gave: while charging at
/// the cap (`at_cap`), the last level read before the cable (`before`) when that is
/// higher than what the cap says; without one, charging at a level that can't be
/// told. Otherwise as read.
pub(super) fn while_charging(read: Battery, at_cap: bool, before: Option<u8>) -> Battery {
    if !(read.charging && at_cap) {
        return read;
    }
    match before {
        Some(level) if level > read.percent => Battery {
            percent: level,
            charging: true,
        },
        _ => Battery::charging_unknown(),
    }
}

/// The boom from status report 64 (headsets 4.1): up (`true`) while byte 2's bit 7
/// is set; `None` when no headset is connected.
pub(super) fn parse_boom(report: &[u8]) -> Option<bool> {
    parse_status(report).map(|_| report[2] & 0x80 != 0)
}

/// The versions in firmware report 66 (4.8): the receiver's, and the headset's
/// (`None` when it reads 0: no headset connected).
pub(super) fn parse_firmware(report: &[u8]) -> Option<(String, Option<String>)> {
    if report.len() < 5 || report[0] != FIRMWARE {
        return None;
    }
    let receiver = format!("{}.{}", report[1], report[2]);
    let headset =
        (report[3] != 0 || report[4] != 0).then(|| format!("{}.{}", report[3], report[4]));
    Some((receiver, headset))
}

/// A report `id` with `body` after it, padded to `len` (4.8).
fn report(id: u8, body: &[u8], len: usize) -> Vec<u8> {
    let mut r = vec![0u8; len.max(1 + body.len())];
    r[0] = id;
    r[1..1 + body.len()].copy_from_slice(body);
    r
}

/// `CB nn` and a register and value per channel, left earcup first (6.3).
pub(super) fn colours(colors: &[Rgb], len: usize) -> Vec<u8> {
    let channels: Vec<u8> = colors.iter().flat_map(|c| [c.r, c.g, c.b]).collect();
    let mut body = vec![channels.len() as u8];
    for (&register, value) in VOID_REGISTERS.iter().zip(channels) {
        body.extend([register, value]);
    }
    report(COLOURS, &body, len)
}

/// A Void-family headset or its receiver.
pub(super) struct VoidDevice<I: HidIo> {
    port: Port<I>,
    lens: gate::Void,
    timing: Timing,
    clock: Clock,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// The wireless models: their status is read.
    battery_model: bool,
    taken: bool,
    /// The user chose Candela's colours (headsets question 6).
    candela: bool,
    started: bool,
    /// When `C8 01 00` last went out.
    control_at: Option<Instant>,
    shown: Option<Vec<Rgb>>,
    /// The last frame Candela gave, for a headset that comes back.
    last: Option<Vec<Rgb>>,
    battery: Option<Battery>,
    /// The last level read while the headset wasn't charging: what it had before
    /// the cable ([`while_charging`]).
    before_cable: Option<u8>,
    /// The boom is up, as the last status said; `None` with no headset.
    boom: Option<bool>,
    /// No headset was there when last looked: the last status said so, or the
    /// firmware report had none.
    absent: bool,
    /// The firmware is read again: a headset connected (headsets 7.7).
    firmware_due: bool,
    status_due: Instant,
    look_due: Instant,
    notes: Vec<String>,
}

impl<I: HidIo> VoidDevice<I> {
    /// Builds the headset; a wireless one is asked for its firmware (whether a
    /// headset is connected, 7.1 step 6) and its status.
    pub(super) fn connect(
        io: I,
        lens: gate::Void,
        model: &'static Model,
        battery: bool,
        meta: Meta,
        timing: Timing,
        clock: Clock,
    ) -> Result<(Self, Vec<String>), String> {
        // No status requests to the wired models (see the module's notes).
        let lens = gate::Void {
            c9: if battery { lens.c9 } else { 0 },
            ..lens
        };
        let lit = lens.leds > 0 && model.lights != Lights::None;
        if lit && (lens.c8 < 3 || lens.cb < 2 + 6 * usize::from(lens.leds)) {
            return Err(super::left_alone(format!(
                "its report descriptor has no C8 and CB output reports of the lengths section 4.8 gives \
                 (C8 {} bytes, CB {} bytes)",
                lens.c8, lens.cb
            )));
        }
        if battery && lens.c9 < 2 {
            return Err(super::left_alone("its report descriptor has no C9 output report (section 4.8)"));
        }
        let zones = match Lamps::of(
            model.lights,
            super::keys::Region::Ansi,
            zone_name(model.kind),
        ) {
            Some(l) if lit => vec![l.zone],
            _ => Vec::new(),
        };
        let now = clock.now();
        let mut device = Self {
            port: Port::new(io, Gate::Void(lens)),
            lens,
            timing,
            clock,
            info: meta.info(model.device_name(), device_kind(model.kind), None),
            zones,
            battery_model: battery,
            taken: false,
            candela: false,
            started: false,
            control_at: None,
            shown: None,
            last: None,
            battery: None,
            before_cable: None,
            boom: None,
            absent: false,
            firmware_due: false,
            status_due: now + STATUS_EVERY,
            look_due: now + LOOK_EVERY,
            notes: Vec::new(),
        };
        if !lit {
            device.notes.push(format!(
                "Corsair {}: Candela reads its battery only; its lighting stays its own.",
                model.device_name()
            ));
        }
        if battery {
            device.read_firmware().map_err(|e| e.to_string())?;
            device.read_status().map_err(|e| e.to_string())?;
            // Just read.
            device.firmware_due = false;
        }
        let notes = device.notes.clone();
        Ok((device, notes))
    }

    fn lit(&self) -> bool {
        !self.zones.is_empty()
    }

    /// `C9 66`: the receiver's and the headset's firmware (7.1 step 6; headsets
    /// 7.7, again when a headset connects).
    fn read_firmware(&mut self) -> DeviceResult<()> {
        self.firmware_due = false;
        let firmware = self.ask(FIRMWARE)?;
        match firmware.as_deref().and_then(parse_firmware) {
            Some((receiver, Some(headset))) => {
                self.info.firmware = Some(format!("{headset} (receiver {receiver})"));
            }
            Some((receiver, None)) => {
                self.absent = true;
                self.info.firmware = Some(format!("receiver {receiver}"));
                tracing::info!(
                    "Corsair {}: no headset is connected to the receiver",
                    self.info.name
                );
            }
            None => tracing::debug!("Corsair {}: no firmware report", self.info.name),
        }
        Ok(())
    }

    /// Takes status report `report`: the battery and the boom, and whether a
    /// headset connected after one that said none was there (its firmware is
    /// then read again, and its colours go out again).
    fn take_status(&mut self, report: &[u8]) {
        let read = parse_status(report);
        if let Some(b) = read.filter(|b| !b.charging) {
            self.before_cable = Some(b.percent);
        }
        self.battery = read.map(|b| while_charging(b, charging_at_cap(report), self.before_cable));
        self.boom = parse_boom(report);
        let there = self.battery.is_some();
        if there && self.absent {
            self.firmware_due = true;
            self.shown = None;
            self.control_at = None;
        }
        self.absent = !there;
    }

    /// Reads the reports waiting, without waiting: status reports come by
    /// themselves when the boom moves or a headset connects (headsets 3.1).
    fn look(&mut self) -> DeviceResult<()> {
        let mut buf = [0u8; INPUT_MAX];
        for _ in 0..LOOK_MAX {
            match self.port.read(&mut buf, Duration::ZERO) {
                Ok(n) if n >= 5 && buf[0] == STATUS => {
                    let report = buf[..n].to_vec();
                    self.take_status(&report);
                }
                Ok(_) => {}
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Sends `C9 what` and waits for input report `what`; a status report that
    /// comes unasked in the meantime is taken as well (4.8).
    fn ask(&mut self, what: u8) -> DeviceResult<Option<Vec<u8>>> {
        let request = report(REQUEST, &[what], self.lens.c9);
        self.port.send(&request, Duration::ZERO, false)?;
        let deadline = Instant::now() + self.timing.reply;
        let mut buf = [0u8; INPUT_MAX];
        let mut found = None;
        for _ in 0..MAX_SKIPPED {
            // Once the answer is there, only what is already waiting is read: the
            // newest status wins.
            let left = match found {
                Some(_) => Duration::ZERO,
                None => deadline.saturating_duration_since(Instant::now()),
            };
            let n = match self.port.read(&mut buf, left) {
                Ok(n) => n,
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e),
            };
            if n >= 5 && buf[0] == what {
                found = Some(buf[..n].to_vec());
            } else if n >= 5 && buf[0] == STATUS && self.battery_model {
                let report = buf[..n].to_vec();
                self.take_status(&report);
            }
        }
        Ok(found)
    }

    fn read_status(&mut self) -> DeviceResult<()> {
        self.status_due = self.clock.now() + STATUS_EVERY;
        if let Some(r) = self.ask(STATUS)? {
            self.take_status(&r);
        }
        Ok(())
    }

    /// `C8 01 00`: host lighting (7.10 step 1).
    fn take(&mut self) -> DeviceResult<()> {
        let r = report(CONTROL, &[0x01, 0x00], self.lens.c8);
        self.port.send(&r, Duration::ZERO, false)?;
        self.control_at = Some(self.clock.now());
        Ok(())
    }

    fn tick(&mut self) -> DeviceResult<()> {
        if !self.battery_model {
            return Ok(());
        }
        let now = self.clock.now();
        if now >= self.look_due {
            self.look_due = now + LOOK_EVERY;
            self.look()?;
        }
        if now >= self.status_due {
            self.read_status()?;
        }
        if self.firmware_due {
            self.read_firmware()?;
        }
        Ok(())
    }

    /// Candela's colours, while the user chose them: `C8 01 00` (7.10 step 1).
    fn light(&mut self) -> DeviceResult<()> {
        if !self.lit() || !self.candela || self.taken {
            return Ok(());
        }
        self.taken = true;
        self.shown = None;
        self.take()
    }

    /// The headset's own lighting and mute button back: `C8 00 00` (7.10 step 4),
    /// if Candela had them.
    fn unlight(&mut self) -> DeviceResult<()> {
        self.shown = None;
        self.last = None;
        self.control_at = None;
        if !std::mem::take(&mut self.taken) {
            return Ok(());
        }
        let r = report(CONTROL, &[0x00, 0x00], self.lens.c8);
        self.port.send(&r, Duration::ZERO, false)
    }

    /// Sends `colors` while Candela has its lighting, unless it shows them.
    fn paint(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        // One CB report per change (7.10 step 2).
        if !self.taken || self.shown.as_deref() == Some(colors) {
            return Ok(());
        }
        let again = self
            .control_at
            .is_none_or(|at| self.clock.now().saturating_duration_since(at) >= CONTROL_AGAIN);
        if again {
            self.take()?;
        }
        self.shown = None;
        let r = colours(colors, self.lens.cb);
        self.port.send(&r, Duration::ZERO, false)?;
        self.shown = Some(colors.to_vec());
        self.last = self.shown.clone();
        Ok(())
    }
}

impl<I: HidIo> Device for VoidDevice<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::live(FPS);
        if self.battery_model {
            // Only so that the status is read, and the boom followed, while
            // nothing else happens.
            caps = caps.with_keepalive(2 * LOOK_EVERY);
        }
        if self.lit() {
            caps = caps.with_note(NOTE_NOTHING_SAVED);
        }
        for note in &self.notes {
            caps = caps.with_note(note.clone());
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.started = true;
        self.shown = None;
        // Only for Candela's colours, while the user chose them (headsets 7.2).
        self.light()
    }

    fn options(&self) -> Vec<DeviceOption> {
        if self.lit() {
            vec![headset::lighting_option(self.candela)]
        } else {
            Vec::new()
        }
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        if key != headset::OPT_MODE || !self.lit() {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        }
        let candela = headset::chooses_candela(value)?;
        if candela == self.candela {
            return Ok(());
        }
        self.candela = candela;
        match (self.started, candela) {
            (false, _) => Ok(()),
            (true, true) => self.light(),
            (true, false) => self.unlight(),
        }
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        match self.boom {
            Some(up) if self.battery_model => {
                vec![headset::boom_reading(&self.info.id, &self.info.name, up)]
            }
            _ => Vec::new(),
        }
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.total_leds() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {}",
                colors.len(),
                self.total_leds()
            )));
        }
        self.tick()?;
        self.paint(colors)
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.tick()?;
        // A headset that came back gets the last frame.
        match self.last.clone() {
            Some(last) => self.paint(&last),
            None => Ok(()),
        }
    }

    fn resend(&self) -> Resend {
        // A report per change (7.10 step 2).
        Resend::NEVER
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        if self.battery_model {
            self.read_status()?;
        }
        Ok(())
    }

    fn battery(&self) -> Option<Battery> {
        self.battery
    }

    fn sleep_lighting(&self) -> SleepLighting {
        if !self.lit() {
            return SleepLighting::none("Candela doesn't drive its lighting.");
        }
        // 7.11: only its own effect is certain to hold while the PC sleeps.
        SleepLighting::none(NOTE_SLEEP).with_effect("own", "Its own lighting")
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            SleepShow::Effect("own") => self.stop(),
            _ => sleep::show_as_frames(self, show),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.started = false;
        // `C8 00 00`: its own lighting (7.10 step 4), if Candela had it.
        self.unlight()
    }
}

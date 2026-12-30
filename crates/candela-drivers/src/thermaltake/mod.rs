//! Thermaltake's fan and light controllers (the first Riing, Riing Plus, Riing Trio
//! and Riing Quad ones and the "LED fan box") and the iRGB Plus power supply.
//!
//! **Experimental.** Nobody has run it on a device yet. Built from the written
//! description in
//! [`docs/protocols/thermaltake.md`](../../../../docs/protocols/thermaltake.md) and
//! Candela's own code alone; section numbers in comments are that description's.
//!
//! What it drives: on a controller, the duty and speed of what hangs on its five
//! ports, and their LEDs one by one (one colour per port on the first series). On
//! the power supply ([`psu`]) readings only.
//!
//! The protocol in short ([`wire`]): one output report without a report id, 64 bytes
//! or 192 on the Quad, answered by one input report that repeats its first two bytes
//! and, for a setting, a result. The answers to settings don't name the port, so one
//! message is open at a time and every answer is read, the lighting's too: unread
//! ones would be taken for later requests', and the "LED fan box" stops listening.
//!
//! The quirks:
//!
//! - Only the messages of section 6.1 can go out ([`wire::Gate`], checked right
//!   before the only write). The message that saves speeds and lighting (`32 53`)
//!   can't, so nothing is ever kept on the controller: after a power cut it runs its
//!   saved profile.
//! - The length of its reports is read from the report descriptor before anything is
//!   sent: on a Quad a 64-byte report counts as a third of a message, so a device
//!   whose reports don't have its family's length isn't driven.
//! - A controller that wasn't started, or lost power, answers `FE`: the start message
//!   goes out and the request once more, then every port's duty, and the next frame in
//!   full. A port that reports another duty than it was given for [`ADRIFT`] gets its
//!   duty again.
//! - Nothing brings the saved profile back without a power cut (question 3), so a
//!   port has no hand-back: it is left at its exit speed. The same after a crash:
//!   the fans stay at the last duty. So a running fan gets at least 20 %, a stop only
//!   where the user allows one, and a port with a pump at least 60 %. The controller
//!   can't tell a pump: the user says so, as for the number of LEDs. A fan that stands
//!   still when Candela lets go of its port gets the 20 %.
//! - A Quad goes back to its own light a few seconds after the last frame, so a still
//!   frame is repeated. The others keep the last colours.
//! - Five ports share about 20 colour messages a second (section 8), and an unchanged
//!   port gets none.
//! - The first series' colour message is unconfirmed: its two sources disagree on its
//!   mode byte (section 6.1, question 16). It sends `00`; a setting switches to `01`.
//!   Either is harmless: nothing is stored, and the wrong one shows the controller's
//!   own flowing colours.
//! - `1f51`, the last id of the first series' range, isn't opened: no public program
//!   opens it (question 17).

mod psu;
#[cfg(test)]
mod tests;
mod wire;

use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo};
use crate::laptop_usb::report_len;
use crate::read_only::{ReadOnly, answer, describe, drain, report_descriptor};
use crate::{Opened, SupportedDevice};
use candela_core::device::OPTION_GROUP_LAYOUT;
use candela_core::sleep::NOTE_FALLS_BACK;
use candela_core::with_parts::{Ports, WithParts};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    FanChannel, FanReading, FanSet, Rgb, SleepLighting, ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;
use std::time::{Duration, Instant};
use wire::{FAN_LOWEST, FIRMWARE, Gate, PORTS, PUMP_FLOOR, START, Series};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "thermaltake";
const VENDOR: &str = "Thermaltake";
const VID: u16 = 0x264A;
const PSU: u16 = 0x2329;

/// How long an answer may take (section 8).
const ANSWER: Duration = Duration::from_millis(250);
/// Requests in a row without an answer, each sent twice, before the controller is
/// opened afresh.
const GIVE_UP: u32 = 3;
/// So long a port may report another duty than it was given.
const ADRIFT: Duration = Duration::from_secs(4);
/// A difference of so many points isn't one: they may get lost on the way.
const NEAR: u8 = 2;
/// Colour messages a second, over all ports (section 8).
const PORT_FRAMES: f32 = 20.0;
/// A Quad's still frame goes out at least this often (section 7.1).
const QUAD_KEEPALIVE: Duration = Duration::from_secs(3);
/// A port's frame this old is repeated on a Quad, changed or not.
const QUAD_AGAIN: Duration = Duration::from_millis(1200);

const FAN: &str = "Fans";
const PUMP: &str = "Pump";
/// The first series' setting for the other colour byte (question 16).
const OTHER_COLOUR: &str = "other_colour_byte";

const OTHER_SOFTWARE_NOTE: &str =
    "Quit TT RGB PLUS while Candela runs: each would take the other's answers.";

/// The controllers: the first and last id of each range, the name and the family
/// (section 2). The DIP switches choose the id within the range. The first series'
/// range ends at `1f50`: `1f51` stands in one source's notes alone, and no public
/// program opens it (question 17).
const RANGES: [(u16, u16, &str, Series); 5] = [
    (0x1F41, 0x1F50, "Riing controller", Series::First),
    (0x1FA5, 0x1FB5, "Riing Plus controller", Series::Plus),
    (0x2135, 0x2145, "Riing Trio controller", Series::Trio),
    (0x2260, 0x2270, "Riing Quad controller", Series::Quad),
    (0x232B, 0x232B, "LED fan box", Series::Quad),
];

const fn count() -> usize {
    let mut n = 1;
    let mut r = 0;
    while r < RANGES.len() {
        n += (RANGES[r].1 - RANGES[r].0) as usize + 1;
        r += 1;
    }
    n
}

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        // No source gives a usage page (question 4): the report lengths are checked.
        interface: Some(0),
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

const fn entries() -> [SupportedDevice; count()] {
    let mut out = [entry(PSU, "iRGB Plus power supply"); count()];
    let (mut at, mut r) = (1, 0);
    while r < RANGES.len() {
        let mut pid = RANGES[r].0;
        while pid <= RANGES[r].1 {
            out[at] = entry(pid, RANGES[r].2);
            at += 1;
            pid += 1;
        }
        r += 1;
    }
    out
}

/// Interface 0 of every id of section 2, except the screens.
pub const SUPPORTED: &[SupportedDevice] = &entries();

/// What Candela does with a device of the table, for the lists of supported devices
/// ([`crate::listed`]): the iRGB Plus power supply is only read, and the controllers
/// have no temperatures.
pub(crate) fn driven(pid: u16) -> crate::listing::Driven {
    use crate::Control::{Fans, Lighting, Power, Pump, Readings, Temperatures};
    use crate::listing::Driven;
    if pid == PSU {
        Driven::Only(&[Power, Temperatures, Readings])
    } else {
        Driven::Only(&[Lighting, Fans, Pump])
    }
}

fn series_of(pid: u16) -> Option<Series> {
    RANGES
        .iter()
        .find(|r| (r.0..=r.1).contains(&pid))
        .map(|r| r.3)
}

/// One port's fan.
#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    /// What Candela wants; `None` while it doesn't manage the port.
    want: Option<u8>,
    /// What the controller last took from Candela.
    sent: Option<u8>,
    /// Its speed and duty as last read, and when.
    seen: Option<(u32, u8, Instant)>,
    /// Since when it reports another duty than `sent`.
    adrift: Option<Instant>,
}

struct Controller<I> {
    io: I,
    gate: Gate,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// The colours each port shows from Candela, and when they went out.
    shown: [Option<(Vec<Rgb>, Instant)>; PORTS],
    slots: [Slot; PORTS],
    silent: u32,
    stopped: bool,
    /// It answered that it wasn't started: it lost what it had from Candela.
    lost: bool,
    /// The duties go out again now, after that.
    restoring: bool,
    /// How often that happened.
    losses: u32,
}

impl<I: HidIo> Controller<I> {
    /// Section 7.1's open sequence: start, firmware, the ports once.
    fn open(io: I, series: Series, info: DeviceInfo) -> DeviceResult<Self> {
        let mut c = Self {
            io,
            gate: Gate::new(series),
            info,
            zones: (1..=PORTS).map(|p| zone(series, p)).collect(),
            shown: Default::default(),
            slots: Default::default(),
            silent: 0,
            stopped: false,
            lost: false,
            restoring: false,
            losses: 0,
        };
        c.ask(&START, |_| Some(()))?;
        let version = c.ask(&FIRMWARE, |r| {
            (r.len() >= 5).then(|| format!("{}.{}.{}", r[2], r[3], r[4]))
        })?;
        c.info.firmware = Some(version);
        c.read_ports()?;
        Ok(c)
    }

    /// Sends `report`, when the gate lets it: the only write.
    fn send(&mut self, report: &[u8]) -> DeviceResult<()> {
        self.gate.check(report).map_err(|why| {
            tracing::error!("{DRIVER}: {why}");
            DeviceError::Protocol(why)
        })?;
        self.io.write(report).map(|_| ())
    }

    /// One message and the answer `take` reads something from. `FE` in place of the
    /// subject means that the controller wasn't started: the start message, then the
    /// message once more, and then the duties. Without an answer it goes out once
    /// more, too.
    fn exchange<T>(&mut self, report: &[u8], take: impl Fn(&[u8]) -> Option<T>) -> DeviceResult<T> {
        let got = self.exchange_once(report, take);
        if got.is_ok() && self.lost && !self.restoring {
            self.restoring = true;
            self.restore();
            self.restoring = false;
        }
        got
    }

    /// Everything it had from Candela before it started afresh (section 7.1, as after
    /// a sleep): the duties now, the colours with the next frame. What doesn't get
    /// through is tried again after the next message.
    fn restore(&mut self) {
        tracing::info!(
            "{}: it started afresh; its duties go out again",
            self.info.name
        );
        self.lost = false;
        self.losses = self.losses.wrapping_add(1);
        self.shown = Default::default();
        for port in 0..PORTS {
            // A port without one is on its way, or gets it from fan control.
            if self.slots[port].sent.is_some()
                && let Err(e) = self.flush(port, true)
            {
                tracing::debug!("{}: port {}: {e}", self.info.name, port + 1);
                self.lost = true;
            }
        }
    }

    fn exchange_once<T>(
        &mut self,
        report: &[u8],
        take: impl Fn(&[u8]) -> Option<T>,
    ) -> DeviceResult<T> {
        let head = [report[1], report[2]];
        let mut started = head == START;
        let mut tries = 0;
        loop {
            drain(&mut self.io)?;
            self.send(report)?;
            // `Ok(None)`: not started.
            let got = answer(&mut self.io, ANSWER, |r| match r {
                [a, 0xFE, ..] if *a == head[0] && head != START => Some(None),
                [a, b, _, ..] if [*a, *b] == head => take(r).map(Some),
                _ => None,
            });
            match got {
                Ok(Some(t)) => {
                    self.silent = 0;
                    return Ok(t);
                }
                Ok(None) if !started => {
                    started = true;
                    self.lost = true;
                    let start = self.gate.series.message(&START);
                    self.send(&start)?;
                    let _ = answer(&mut self.io, ANSWER, |r| {
                        r.starts_with(&START).then_some(())
                    });
                }
                Ok(None) => {
                    return Err(DeviceError::Protocol(
                        "the controller still says it wasn't started".into(),
                    ));
                }
                Err(DeviceError::Timeout) if tries == 0 => tries += 1,
                Err(DeviceError::Timeout) => {
                    self.silent += 1;
                    return Err(if self.silent >= GIVE_UP {
                        DeviceError::Disconnected
                    } else {
                        DeviceError::Timeout
                    });
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn ask<T>(&mut self, head: &[u8], take: impl Fn(&[u8]) -> Option<T>) -> DeviceResult<T> {
        let report = self.gate.series.message(head);
        self.exchange(&report, take)
    }

    /// A setting: its result must not be a refusal. The first series' answer to
    /// colours says nothing that is known (section 6.1).
    fn set(&mut self, report: &[u8]) -> DeviceResult<()> {
        let any = self.gate.series == Series::First && report[2] == 0x52;
        match self.exchange(report, |r| Some(r[2]))? {
            0xFE if !any => Err(DeviceError::Protocol(format!(
                "the controller refused a setting of port {}",
                report[3]
            ))),
            _ => Ok(()),
        }
    }

    fn read_ports(&mut self) -> DeviceResult<()> {
        for port in 1..=PORTS as u8 {
            let (rpm, duty) = self.ask(&[0x33, 0x51, port], |r| {
                (r.len() >= 7 && r[2] == port)
                    .then(|| (u32::from(u16::from_le_bytes([r[5], r[6]])), r[4]))
            })?;
            let slot = &mut self.slots[usize::from(port) - 1];
            slot.seen = Some((rpm, duty, Instant::now()));
            let off = slot.want.is_some() && slot.sent.is_some_and(|s| s.abs_diff(duty) > NEAR);
            if !off {
                slot.adrift = None;
            } else if slot.adrift.get_or_insert_with(Instant::now).elapsed() >= ADRIFT {
                // Fan control's next command goes out.
                (slot.sent, slot.adrift) = (None, None);
            }
        }
        Ok(())
    }

    fn channel(&self, port: usize) -> FanChannel {
        let (id, name) = (format!("port{}", port + 1), format!("Port {}", port + 1));
        // It keeps its duty while the PC restarts, or is off with standby power. Opened,
        // it takes a duty at once, and a release sends nothing after one that isn't 0:
        // the emergency service rescues a port with one set
        // (`the_emergency_service_rescues_ports_with_one_set`).
        if self.gate.pump[port] {
            return FanChannel::pump(id, name, f32::from(PUMP_FLOOR))
                .without_hand_back()
                .kept_without_power()
                .rescued_by_one_set();
        }
        let fan = FanChannel::fan(id, name, 1)
            .without_hand_back()
            .kept_without_power()
            .rescued_by_one_set();
        if self.gate.may_stop[port] {
            fan.with_stop(true)
        } else {
            fan.with_min_duty(f32::from(FAN_LOWEST))
        }
    }

    /// `duty` as the port may get it.
    fn allowed_duty(&self, port: usize, duty: f32) -> u8 {
        match self.channel(port).clamp(duty).round() as u8 {
            0 => 0,
            d => d.max(FAN_LOWEST),
        }
    }

    /// Sends port `port` its duty if it changed; `again`: also if not.
    fn flush(&mut self, port: usize, again: bool) -> DeviceResult<()> {
        let slot = self.slots[port];
        let Some(duty) = slot.want.or(slot.sent.filter(|_| again)) else {
            return Ok(());
        };
        let duty = self.allowed_duty(port, f32::from(duty));
        if slot.sent == Some(duty) && !again {
            return Ok(());
        }
        let report = self.gate.series.duty(port as u8 + 1, duty);
        // Until it is answered nobody knows which duty the controller has.
        (self.slots[port].sent, self.slots[port].adrift) = (None, None);
        self.slots[port].want = slot.want.or(Some(duty));
        let done = self.set(&report);
        self.slots[port].want = slot.want;
        // A released port that missed its duty gets it again after the next start.
        self.slots[port].sent = if done.is_ok() || slot.want.is_none() {
            Some(duty)
        } else {
            None
        };
        done
    }

    /// Whether port `port` needs `colours`.
    fn due(&self, port: usize, colours: &[Rgb]) -> bool {
        match &self.shown[port] {
            Some((shown, at)) => {
                shown != colours || (self.gate.series == Series::Quad && at.elapsed() >= QUAD_AGAIN)
            }
            None => true,
        }
    }
}

fn zone(series: Series, port: usize) -> ZoneInfo {
    let name = format!("Port {port}");
    let leds = series.usual_leds();
    if series == Series::First {
        ZoneInfo::new(name, leds, ZoneLayout::Single)
    } else {
        ZoneInfo::new(name, leds, ZoneLayout::Linear).resizable(0, series.max_leds())
    }
}

/// The port an option's key names, `port<n>_<what>`.
fn option_port(key: &str, what: &str) -> Option<usize> {
    let n: usize = key.strip_prefix("port")?.strip_suffix(what)?.parse().ok()?;
    n.checked_sub(1).filter(|&p| p < PORTS)
}

fn port_of(channel: &str) -> DeviceResult<usize> {
    option_port(channel, "")
        .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))
}

impl<I: HidIo> Device for Controller<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let lit = self.zones.iter().filter(|z| z.led_count > 0).count();
        let caps = Capabilities::live(PORT_FRAMES / lit.max(1) as f32)
            .with_note(
                "Untested. The controller doesn't say what hangs on its ports: set the LEDs, and \
                 mark a pump as one.",
            )
            .with_note(
                "After a crash its fans keep their last speed. Its saved profile comes back only \
                 after a power cut.",
            )
            .with_note(OTHER_SOFTWARE_NOTE);
        let caps = match self.gate.series {
            Series::First => caps.with_note(
                "Its lighting is unconfirmed: if the ports show the controller's own flowing \
                 colours instead of the colour you chose, turn on Other colour byte.",
            ),
            Series::Plus => caps.with_note(
                "A Floe Riing pump head has 12 LEDs by two sources and 6 by a third: set its \
                 port to 12, or try 6.",
            ),
            _ => caps,
        };
        if self.gate.series == Series::Quad {
            caps.with_keepalive(QUAD_KEEPALIVE)
        } else {
            caps
        }
    }

    /// The LED count only says how many colours go out: nothing is written for it.
    fn lend_ports(&self) -> Result<usize, String> {
        Ok(usize::MAX)
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        let z = self
            .zones
            .get_mut(zone)
            .filter(|z| {
                z.resizable
                    .is_some_and(|[a, b]| (a..=b).contains(&led_count))
            })
            .ok_or_else(|| {
                DeviceError::Unsupported(format!("no port takes {led_count} LEDs there"))
            })?;
        z.led_count = led_count;
        self.shown[zone] = None;
        Ok(())
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        if std::mem::take(&mut self.stopped) {
            // It may have lost power: start it, then everything it had from Candela.
            self.lost = false;
            let start = self.ask(&START, |_| Some(()));
            for port in 0..PORTS {
                if let Err(e) = start.clone().and_then(|()| self.flush(port, true)) {
                    self.stopped = true;
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.total_leds() {
            return Err(DeviceError::Protocol(format!(
                "expected {} colours, got {}",
                self.total_leds(),
                colors.len()
            )));
        }
        let mut rest = colors;
        for port in 0..PORTS {
            let (leds, after) = rest.split_at(self.zones[port].led_count);
            rest = after;
            if leds.is_empty() || !self.due(port, leds) {
                continue;
            }
            self.shown[port] = None;
            let losses = self.losses;
            for m in self.gate.series.colours(port as u8 + 1, leds, self.gate.first_mode()) {
                self.set(&m)?;
            }
            // Part of it may have gone to the controller before it started afresh.
            if self.losses == losses {
                self.shown[port] = Some((leds.to_vec(), Instant::now()));
            }
        }
        Ok(())
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        let last: Vec<Rgb> = self
            .shown
            .iter()
            .flatten()
            .flat_map(|(leds, _)| leds.clone())
            .collect();
        // Nothing to repeat before the first whole frame.
        if last.len() == self.total_leds() {
            self.write_frame(&last)?;
        }
        Ok(())
    }

    fn forget_shown(&mut self) {
        self.shown = Default::default();
    }

    fn options(&self) -> Vec<DeviceOption> {
        let colour = (self.gate.series == Series::First).then(|| {
            DeviceOption::boolean(
                OTHER_COLOUR,
                "Other colour byte",
                "The first Riing's colour message is unconfirmed. Turn this on if the ports show \
                 the controller's own flowing colours instead of the colour you chose.",
                self.gate.other_colour,
                false,
            )
        });
        (0..PORTS)
            .flat_map(|p| {
                let n = p + 1;
                let use_of = if self.gate.pump[p] { PUMP } else { FAN };
                let on = DeviceOption::choice(
                    format!("port{n}_drives"),
                    format!("Port {n} drives"),
                    "For a port that must never run slowly: as Pump it never gets less than 60 %. \
                     Candela knows of no Thermaltake pump that takes its speed from a port.",
                    &[FAN, PUMP],
                    use_of,
                    FAN,
                )
                .in_group(OPTION_GROUP_LAYOUT);
                let stop = DeviceOption::boolean(
                    format!("port{n}_may_stop"),
                    format!("Port {n}: fans may stop"),
                    "Lets fan control send 0 %. After a crash the emergency service sets them to \
                     full speed; where it can't, they stay stopped until Candela runs again.",
                    self.gate.may_stop[p],
                    false,
                );
                [on, stop]
            })
            .chain(colour)
            .collect()
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        if key == OTHER_COLOUR {
            self.gate.other_colour = value == true;
            // The next frame goes out with it.
            self.forget_shown();
            return Ok(());
        }
        let port = if let Some(p) = option_port(key, "_drives") {
            self.gate.pump[p] = value == PUMP;
            p
        } else if let Some(p) = option_port(key, "_may_stop") {
            self.gate.may_stop[p] = value == true;
            p
        } else {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        };
        // A duty from before that the port may no longer have is raised at once.
        if let Some(sent) = self.slots[port].sent
            && sent != self.allowed_duty(port, f32::from(sent))
        {
            self.flush(port, true)?;
        }
        Ok(())
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        (0..PORTS).map(|p| self.channel(p)).collect()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let port = port_of(channel)?;
        match set {
            FanSet::Duty(d) => {
                self.slots[port].want = Some(self.allowed_duty(port, d));
                self.flush(port, false)
            }
            // Nothing takes a port over: the last duty stays.
            FanSet::Hardware => Ok(()),
            FanSet::Release => {
                let slot = &mut self.slots[port];
                let last = slot.want.take().or(slot.sent);
                if last != Some(0) {
                    return Ok(());
                }
                // Nobody would start it again.
                slot.sent = Some(FAN_LOWEST);
                self.flush(port, true)
            }
        }
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        if self.slots.iter().any(|s| s.want.is_some())
            && let Err(e) = self.read_ports()
        {
            tracing::debug!("{}: reading its ports: {e}", self.info.name);
        }
        (0..PORTS)
            .map(|p| {
                let seen = self.slots[p]
                    .seen
                    .filter(|s| s.2.elapsed() < Duration::from_secs(3));
                FanReading::new(
                    format!("port{}", p + 1),
                    seen.map(|s| s.0),
                    seen.map(|s| f32::from(s.1)),
                )
            })
            .collect()
    }

    fn sleep_lighting(&self) -> SleepLighting {
        if self.gate.series == Series::Quad {
            SleepLighting::none(NOTE_FALLS_BACK)
        } else {
            SleepLighting::off_and_dim()
        }
    }

    /// The fans have their exit speeds from the service by now. No message brings
    /// the own lighting back; a Quad's comes by itself.
    fn stop(&mut self) -> DeviceResult<()> {
        self.stopped = true;
        Ok(())
    }
}

/// Opens interface 0 of a controller or the power supply once its reports have the
/// length of its family.
pub fn open(api: &HidApi, found: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_device(api, found, entry), Vec::new())
}

fn open_device(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let pid = found.product_id();
    if found.vendor_id() != VID || entry.pid != Some(pid) {
        return Err(format!("{DRIVER}: opens each id only as itself"));
    }
    let io = hid_util::open_device(api, found)?;
    let series = series_of(pid);
    let want = series.map_or(64, Series::report);
    let desc = report_descriptor(&io)?;
    check_descriptor(&desc, want)?;
    let kind = if series.is_some() {
        DeviceKind::Controller
    } else {
        DeviceKind::PowerSupply
    };
    let id = hid_util::device_id(DRIVER, found);
    let info = describe(found, id, (VENDOR, entry.name), kind, DRIVER);
    let failed = |e: DeviceError| format!("{VENDOR} {}: {e}", entry.name);
    match series {
        Some(series) => {
            let c = Controller::open(io, series, info).map_err(failed)?;
            Ok(WithParts::wrap(Box::new(c), Ports::resizable()))
        }
        None => {
            let psu = psu::Psu::open(io, info).map_err(failed)?;
            Ok(Box::new(ReadOnly::new(psu)))
        }
    }
}

/// Output reports of `want` bytes and 64-byte input reports, without report ids.
fn check_descriptor(desc: &[u8], want: usize) -> Result<(), String> {
    let out = report_len(desc, Kind::Output, 0);
    let back = report_len(desc, Kind::Input, 0);
    if out != Some(want + 1) || back != Some(65) {
        return Err(format!(
            "its reports ({out:?} out, {back:?} in) aren't this family's ({}, 65); Candela sends \
             nothing to it",
            want + 1
        ));
    }
    Ok(())
}

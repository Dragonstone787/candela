//! Corsair's Hydro coolers with their own USB link: the H100i and H115i RGB
//! PLATINUM and PLATINUM SE, the H60i to H150i RGB PRO XT and the H60i to H150i RGB
//! ELITE (`1b1c:0c17` to `0c41`, section 2.2). Built from the written description
//! in
//! [`docs/protocols/corsair-coolers-psu.md`](../../../../docs/protocols/corsair-coolers-psu.md)
//! alone (sections 2.2, 2.4, 3 to 9, 11 and 13).
//!
//! What it does: reads the cooler's status once a second (liquid temperature, pump
//! and fan speeds); lights the pump head (and the Platinum fans) LED by LED, live,
//! never saved; and, once the user picks a fan mode for one of its fans, sets the
//! fans' duties and the pump mode the user chose.
//!
//! The protocol in short ([`message`]): every message is one 64-byte report with a
//! counter, a channel and a CRC-8, answered by a status report. The lighting needs a
//! setup and two LED maps (identity maps: LED n shows colour n) before colours, 20
//! LEDs a message. The fans and the pump take one cooling message (and a second one
//! for the third fan on the 360 mm models): per fan a curve the cooler runs on its
//! liquid temperature, or a fixed duty; for the pump one of three modes.
//!
//! A duty fan control sets goes out as such a curve ([`FanMode::Held`]): flat, then
//! rising to 100 % at 60 °C. The cooler has no keepalive and keeps its last settings
//! (section 7.2), so with a fixed duty the fans would stay slow however hot it gets
//! if Candela died for good. While the cooler reports no liquid temperature the duty
//! goes out as a fixed one.
//!
//! The quirks:
//!
//! - Only the messages of section 6.2 go out, each in its shape: an allow-list
//!   ([`gate`]) checks every message right before the only write. Nothing is ever
//!   saved in the cooler (the save switch stays 00), the cooler is never restarted,
//!   and its own lighting effect is never set up.
//! - The counter: the first message (a status request) carries 1; after that each
//!   message takes the counter after the one in the cooler's last answer, as other
//!   programs (iCUE) make it jump. On a sequence or checksum error the message goes
//!   out once more. (Which counter the first message should carry, and what an
//!   answer with a sequence error holds in byte 1, is open question 23.)
//! - Fans: nothing goes to them before the user picks a mode for one of them. Then
//!   every cooling message carries every fan (the cooler may run fans left out at
//!   full speed): the duty from Candela's curves for the fans fan control
//!   manages, Candela's curve run by the cooler for the others. When Candela stops,
//!   the fans it still manages go to that curve, at 100 % by 60 °C. The settings go
//!   out again every few seconds while fan control manages a fan, as the cooler
//!   forgets them when it restarts.
//! - On firmware older than 1.1.0 fan settings reached only fan 1 (issue 201 in the
//!   description's sources): Candela only reads such a cooler.
//! - The lighting keeps Candela's last colours when it stops; the cooler shows its
//!   own effect again after a power cut.
//! - On Windows each message and its answer hold the lock Corsair programs share.
//! - These coolers have no serial number: twins are told apart by their USB port.
//! - The emergency service rescues the fans with the cooling messages once
//!   ([`Hydro::rescue_fans`]): every fan at full speed (on Candela's curve where its
//!   entry hands it back) and the pump in extreme, its fastest mode. Every message
//!   carries the pump and its fans, so those not asked for get full speed and extreme
//!   too, never slower than what they had; the pump then stays in extreme until Candela
//!   sets the cooler again or it loses power. On firmware older than 1.1.0 they are
//!   left as they are.

mod gate;
pub(crate) mod message;
mod models;
#[cfg(test)]
mod tests;

pub use models::SUPPORTED;

use crate::corsair_guard::Guard;
use crate::hid_util::{self, HidIo};
use crate::{Opened, SupportedDevice};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    FanChannel, FanReading, FanSet, Rgb, SensorKind, SensorReading, Weight, ZoneInfo, ZoneLayout,
};
use gate::{FAN_MIN_PERCENT, Gate};
use hidapi::HidApi;
use message::{
    Data, FanMode, LEDS_PER_MAP, LEDS_PER_MESSAGE, MESSAGE, PumpMode, REPORT, Status, channel, code,
};
use models::{Model, Variant};
/// The ids this driver never opens, for the rules' registry ([`crate::rules::NEVER_OPEN`]).
pub(crate) use models::{CORSAIR, NEVER};
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "corsair_hydro";

/// How long to wait for the lock other Corsair programs share.
const LOCK_WAIT_MS: u32 = 500;
/// Answers to other programs' messages skipped while waiting for one.
const MAX_SKIPPED: usize = 16;
/// Waiting answers emptied out before each message.
const DRAIN_MAX: usize = 32;
/// A status request when nothing was heard for this long: once a second (section
/// 7.2), a little less so the once-a-second calls never find it not quite due.
const POLL: Duration = Duration::from_millis(900);
/// The worker calls [`Device::keepalive`] every half of this when no frame goes
/// out: once a second.
const KEEPALIVE: Duration = Duration::from_secs(2);
/// Readings older than this are not shown.
const STALE: Duration = Duration::from_secs(3);
/// The cooling settings go out again this often while fan control manages a fan
/// (section 7.2: "once every few seconds").
const RESEND: Duration = Duration::from_secs(5);
/// At most this many frames a second (section 8: Candela's guess).
const MAX_FPS: f32 = 20.0;
/// The firmware fan settings need (section 7.2).
const FIRMWARE_FOR_FANS: (u8, u8, u8) = (1, 1, 0);
/// The liquid temperatures shown, °C (Candela's bounds).
const LIQUID_RANGE: std::ops::RangeInclusive<f32> = 0.0..=100.0;

const OPTION_PUMP: &str = "pump_mode";

const NOTE_PUMP: &str = "The pump has three modes and no speed of its own: pick one under Pump mode. It goes out \
    with the fan settings, once fan control manages one of this cooler's fans, and stays when Candela stops.";
const NOTE_STOP: &str = "When Candela stops, the fans it still manages run on a curve the cooler follows by itself \
    (100 % at 60 °C liquid temperature), unless their exit setting says otherwise; the pump keeps its mode. The \
    lighting keeps Candela's last colours until the cooler loses power.";
const NOTE_ICUE: &str = "iCUE doesn't wait for other programs while it talks to the cooler, so with iCUE running \
    some readings may be skipped, and the last program to write sets the lighting and the fans.";
const NOTE_ONE_FAN: &str =
    "Its controller has two fan channels, though the kit comes with one fan.";
const PUMP_FAULT: &str = "The cooler reports a pump fault: check that the pump runs and is powered.";
const SENSOR_FAULT: &str = "The cooler reports a fault of its liquid temperature sensor.";
const OTHER_FAULT: &str = "The cooler reports an error (status 30).";
const NOTE_SAVING: &str = "The cooler reported saving its settings: another program asked it to (Candela never \
    does).";

/// The waits of section 8; none in tests.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    /// Before the very first message after opening.
    first_write: Duration,
    /// After each message.
    after_message: Duration,
    /// Between the steps of the lighting setup.
    setup_gap: Duration,
    /// How long an answer may take.
    answer: Duration,
    /// Without an answer for this long it is reported as not answering.
    silent: Duration,
}

impl Timing {
    const REAL: Timing = Timing {
        first_write: Duration::from_millis(60),
        after_message: Duration::from_millis(5),
        setup_gap: Duration::from_millis(50),
        answer: Duration::from_millis(100),
        silent: Duration::from_secs(8),
    };

    #[cfg(test)]
    const NONE: Timing = Timing {
        first_write: Duration::ZERO,
        after_message: Duration::ZERO,
        setup_gap: Duration::ZERO,
        answer: Duration::ZERO,
        silent: Duration::from_secs(3600),
    };
}

fn pause(d: Duration) {
    if !d.is_zero() {
        std::thread::sleep(d);
    }
}

/// What went wrong talking to the cooler.
#[derive(Debug)]
enum HydroError {
    /// Another program kept the shared lock.
    Busy,
    /// No answer.
    Timeout,
    /// The allow-list refused a message (a bug: nothing else asks for one).
    Refused(String),
    /// The cooler answered with an error twice (status 10 or 20).
    Rejected(u8),
    Io(DeviceError),
}

impl From<DeviceError> for HydroError {
    fn from(e: DeviceError) -> Self {
        match e {
            DeviceError::Timeout => HydroError::Timeout,
            e => HydroError::Io(e),
        }
    }
}

impl From<HydroError> for DeviceError {
    fn from(e: HydroError) -> Self {
        match e {
            HydroError::Busy => {
                DeviceError::Io("another program kept the lock Corsair programs share".into())
            }
            HydroError::Timeout => DeviceError::Timeout,
            HydroError::Refused(why) => DeviceError::Protocol(why),
            HydroError::Rejected(code) => DeviceError::Protocol(format!(
                "the cooler refused the message twice (status {code:02X})"
            )),
            HydroError::Io(e) => e,
        }
    }
}

type HydroResult<T> = Result<T, HydroError>;

/// What one answer says.
enum Heard {
    Status(Status),
    /// A sequence or checksum error: the message goes out once more.
    Again(u8),
}

/// Messages and their answers, with the counter.
struct Link<I> {
    io: I,
    guard: Guard,
    gate: Gate,
    timing: Timing,
    /// The last counter sent or heard (0 before the first message).
    counter: u8,
    /// No message went out since the cooler was opened.
    first: bool,
    /// The last status report that answered one of Candela's messages, and when.
    heard: Option<(Status, Instant)>,
    /// Since when messages have gone unanswered.
    silent_since: Option<Instant>,
}

impl<I: HidIo> Link<I> {
    fn new(io: I, guard: Guard, gate: Gate, timing: Timing) -> Self {
        Self {
            io,
            guard,
            gate,
            timing,
            counter: 0,
            first: true,
            heard: None,
            silent_since: None,
        }
    }

    /// Empties answers that wait (Open Link Hub does so before each write).
    fn drain(&mut self) {
        let mut buf = [0u8; MESSAGE];
        for _ in 0..DRAIN_MAX {
            if self.io.read_timeout(&mut buf, 0).is_err() {
                break;
            }
        }
    }

    /// Sends `data` on `ch` with the next counter and returns the cooler's status
    /// report, noting since when none came.
    fn exchange(&mut self, ch: u8, data: &Data) -> HydroResult<Status> {
        let r = self.exchange_now(ch, data);
        match r {
            Err(HydroError::Timeout) => {
                self.silent_since.get_or_insert_with(Instant::now);
            }
            Err(HydroError::Busy) => {}
            _ => self.silent_since = None,
        }
        r
    }

    /// [`Self::exchange`] itself. Holds the shared lock throughout. The only write:
    /// the allow-list checks the message right before it.
    fn exchange_now(&mut self, ch: u8, data: &Data) -> HydroResult<Status> {
        let _held = self.guard.lock(LOCK_WAIT_MS).ok_or(HydroError::Busy)?;
        if std::mem::take(&mut self.first) {
            pause(self.timing.first_write);
        }
        for attempt in 0..2 {
            self.drain();
            let counter = message::next_counter(self.counter);
            let seq = message::sequence(counter, ch);
            let report = message::report(seq, data);
            self.write(&report)?;
            self.counter = counter;
            pause(self.timing.after_message);
            match self.answer(seq)? {
                Heard::Status(s) => {
                    self.heard = Some((s, Instant::now()));
                    return Ok(s);
                }
                Heard::Again(code) if attempt == 0 => {
                    tracing::debug!(
                        "corsair_hydro: status {code:02X}: the message goes out once more"
                    );
                }
                Heard::Again(code) => return Err(HydroError::Rejected(code)),
            }
        }
        Err(HydroError::Timeout)
    }

    /// Writes `report` when the allow-list lets it through.
    fn write(&mut self, report: &[u8; REPORT]) -> HydroResult<()> {
        self.gate.check(report).map_err(HydroError::Refused)?;
        self.io.write(report)?;
        self.gate.sent(report);
        Ok(())
    }

    /// The answer to the message with sequence byte `seq` (section 5.2): a status
    /// report with a good checksum that echoes it, or one that reports a sequence
    /// error. Every good report's counter is followed; reports answering other
    /// programs are skipped. Each read waits only until the deadline (past it, it
    /// takes only what already came), and at most [`MAX_SKIPPED`] reports are
    /// looked at.
    fn answer(&mut self, seq: u8) -> HydroResult<Heard> {
        let deadline = Instant::now() + self.timing.answer;
        let mut buf = [0u8; MESSAGE];
        for _ in 0..MAX_SKIPPED {
            let left = deadline.saturating_duration_since(Instant::now());
            let n = self.io.read_timeout(&mut buf, left.as_millis() as i32)?;
            let r = &buf[..n];
            if !message::good_answer(r) {
                continue;
            }
            let theirs = r[1] >> 3;
            if (1..=message::COUNTER_MAX).contains(&theirs) {
                self.counter = theirs;
            }
            let code = r[4];
            if r[1] == seq || code == code::SEQUENCE {
                return Ok(match code {
                    code::SEQUENCE | code::CHECKSUM => Heard::Again(code),
                    _ => Heard::Status(message::status(r)),
                });
            }
        }
        Err(HydroError::Timeout)
    }
}

/// Where the cooler was found.
pub(crate) struct Meta {
    pub id: String,
    pub location: String,
}

/// The pump head's LEDs on a 5 × 5 grid, row by row (section 9).
const PUMP_GRID: [Option<u16>; 25] = {
    const N: Option<u16> = None;
    [
        N,
        Some(11),
        Some(12),
        Some(13),
        N,
        Some(10),
        N,
        Some(1),
        N,
        Some(14),
        Some(9),
        Some(0),
        N,
        Some(2),
        Some(15),
        Some(8),
        N,
        Some(3),
        N,
        Some(4),
        N,
        Some(7),
        Some(6),
        Some(5),
        N,
    ]
};
/// LEDs in the pump head.
const PUMP_LEDS: usize = 16;

/// The zones in LED order: the pump head, then (Platinum) fan 1 and fan 2 above
/// it, side by side. The fans' LEDs go round as rings in their order: section 9
/// doesn't place them (open question 26).
fn layout(model: &Model) -> Vec<ZoneInfo> {
    let pump = ZoneInfo::new(
        "Pump head",
        PUMP_LEDS,
        ZoneLayout::Matrix {
            width: 5,
            height: 5,
            map: PUMP_GRID.to_vec(),
        },
    );
    if model.fan_leds == 0 {
        return vec![pump];
    }
    let n = usize::from(model.fan_leds);
    vec![
        pump.with_rect([0.25, 0.5, 0.5, 0.5]),
        ZoneInfo::new("Fan 1", n, ZoneLayout::Ring).with_rect([0.0, 0.0, 0.5, 0.5]),
        ZoneInfo::new("Fan 2", n, ZoneLayout::Ring).with_rect([0.5, 0.0, 0.5, 0.5]),
    ]
}

/// A Hydro cooler.
pub(crate) struct Hydro<I: HidIo> {
    link: Link<I>,
    model: &'static Model,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// Fan settings may go out (firmware 1.1.0 or later).
    fans_allowed: bool,
    /// What each fan runs, once Candela set it (`None`: never).
    fans: [Option<FanMode>; 3],
    /// The fans fan control manages now (set, and not released since).
    managed: [bool; 3],
    /// The pump mode the user picked.
    pump: PumpMode,
    /// The cooling messages the cooler has from Candela, and when they went out.
    cooling_sent: Option<(Vec<(u8, Data)>, Instant)>,
    /// Cooling settings after those failed on the way and may have arrived all the
    /// same: nobody knows which ones the cooler has.
    cooling_unsure: bool,
    /// The colour messages the cooler shows, one per 20 LEDs.
    shown: Vec<Option<Data>>,
    /// The lighting setup and the maps went out since it was opened or woken.
    lit: bool,
    polled: Option<Instant>,
    /// Why the last status request failed, until the next one goes out: a call in
    /// between that has nothing to send says so too.
    poll_error: Option<DeviceError>,
    /// It was stopped (paused, or the PC slept): the next start sets it up afresh.
    stopped: bool,
    /// The status code last reported in the log.
    reported: u8,
}

impl<I: HidIo> Hydro<I> {
    fn fresh_status(&self) -> Option<Status> {
        self.link
            .heard
            .filter(|(_, at)| at.elapsed() < STALE)
            .map(|(s, _)| s)
    }

    /// A status request, when nothing was heard from the cooler for a second.
    fn poll_due(&mut self) -> HydroResult<()> {
        let recent = |t: Option<Instant>| t.is_some_and(|t| t.elapsed() < POLL);
        if recent(self.link.heard.map(|(_, at)| at)) {
            return Ok(());
        }
        if recent(self.polled) {
            return self.poll_error.clone().map_or(Ok(()), |e| Err(e.into()));
        }
        self.polled = Some(Instant::now());
        self.poll_error = None;
        match self
            .link
            .exchange(channel::CONTROL, &message::status_request())
        {
            Ok(_) => Ok(()),
            Err(HydroError::Busy) => Err(HydroError::Busy),
            Err(e) => {
                let e = DeviceError::from(e);
                self.poll_error = Some(e.clone());
                Err(e.into())
            }
        }
    }

    /// `e` as the device's error: a cooler that has said nothing for a while is
    /// reported as not answering, so the service closes it and opens it again now
    /// and then.
    fn failed(&self, e: HydroError) -> DeviceError {
        let silent = self
            .link
            .silent_since
            .is_some_and(|t| t.elapsed() >= self.link.timing.silent);
        if silent && matches!(e, HydroError::Timeout) {
            return DeviceError::NotAnswering(format!(
                "The {} stopped answering. Close iCUE if it runs; else switch the PC fully off to reset it. Its \
                 fans and pump keep their last setting.",
                self.info.name
            ));
        }
        e.into()
    }

    /// The cooler reports a liquid temperature its fans' curve can follow.
    fn liquid_known(&self) -> bool {
        self.link
            .heard
            .is_none_or(|(s, _)| s.code != code::SENSOR_FAULT && LIQUID_RANGE.contains(&s.liquid))
    }

    /// Logs a status code once each time it changes (section 5.2). The code is read
    /// as one value, not as flags (open question 27): any other value is logged
    /// and changes nothing.
    fn review(&mut self) {
        let Some((s, _)) = self.link.heard else {
            return;
        };
        if s.code == self.reported {
            return;
        }
        self.reported = s.code;
        let name = &self.info.name;
        match s.code {
            code::FINE => tracing::info!("{name}: the cooler reports no fault"),
            code::SENSOR_FAULT => tracing::warn!("{name}: {SENSOR_FAULT}"),
            code::PUMP_FAULT => tracing::warn!("{name}: {PUMP_FAULT}"),
            code::SAVING => tracing::warn!("{name}: {NOTE_SAVING}"),
            code::OTHER => tracing::warn!("{name}: {OTHER_FAULT}"),
            c => tracing::info!("{name}: the cooler reports status {c:02X}"),
        }
    }

    /// The lighting setup and the LED maps (section 7.2), unless the cooler has
    /// them; then the next frame goes out whole.
    fn light(&mut self) -> HydroResult<()> {
        if self.lit {
            return Ok(());
        }
        let gap = self.link.timing.setup_gap;
        self.link
            .exchange(channel::SETUP, &message::direct_setup())?;
        pause(gap);
        self.link
            .exchange(channel::MAP_1, &message::identity_map(0))?;
        pause(gap);
        if self.model.second_map {
            self.link
                .exchange(channel::MAP_2, &message::identity_map(LEDS_PER_MAP as u8))?;
            pause(gap);
        }
        self.lit = true;
        self.forget_shown();
        Ok(())
    }

    /// The cooling messages for what the fans run now: on HY3 the third fan's
    /// first, then the main one. A fan Candela never set runs Candela's curve.
    fn cooling_messages(&self) -> Vec<(u8, Data)> {
        let liquid = self.liquid_known();
        let mode = |i: usize| match self.fans[i].unwrap_or(FanMode::Curve) {
            FanMode::Held(duty) if !liquid => FanMode::Fixed(duty),
            mode => mode,
        };
        let mut out = Vec::with_capacity(2);
        if self.model.variant == Variant::Hy3 {
            out.push((channel::MAP_2, message::third_fan(mode(2))));
        }
        out.push((
            channel::CONTROL,
            message::cooling(mode(0), mode(1), self.pump),
        ));
        out
    }

    /// Sends the cooling settings when they changed, when `force`d, or when they
    /// are due again; never before Candela set a fan.
    fn send_cooling(&mut self, force: bool) -> HydroResult<()> {
        if self.fans.iter().all(Option::is_none) {
            return Ok(());
        }
        let messages = self.cooling_messages();
        let managed = self.managed.iter().any(|&m| m);
        let due = match &self.cooling_sent {
            None => true,
            Some((sent, at)) => {
                force || self.cooling_unsure || *sent != messages || (managed && at.elapsed() >= RESEND)
            }
        };
        if !due {
            return Ok(());
        }
        for (i, (ch, data)) in messages.iter().enumerate() {
            match self.link.exchange(*ch, data) {
                Ok(_) => {}
                // Nothing was sent, so the cooler still has what it had.
                Err(HydroError::Busy) if i == 0 => return Err(HydroError::Busy),
                Err(e) => {
                    self.cooling_unsure = true;
                    return Err(e);
                }
            }
        }
        self.cooling_sent = Some((messages, Instant::now()));
        self.cooling_unsure = false;
        Ok(())
    }

    /// The status request and the cooling settings, when due; a busy lock waits for
    /// the next time.
    fn upkeep(&mut self) -> DeviceResult<()> {
        let r = self.poll_due().and_then(|()| self.send_cooling(false));
        self.review();
        match r {
            Ok(()) | Err(HydroError::Busy) => Ok(()),
            Err(e) => Err(self.failed(e)),
        }
    }

    /// The fan channel `id`'s index.
    fn fan_index(&self, id: &str) -> Option<usize> {
        id.strip_prefix("fan")
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| n.checked_sub(1))
            .filter(|&i| i < self.model.fan_channels())
    }

    fn fan_channel(&self, i: usize) -> FanChannel {
        let fans = u8::from(!(self.model.one_fan && i == 1));
        FanChannel::fan(format!("fan{}", i + 1), format!("Fan {}", i + 1), fans)
            .with_min_duty(FAN_MIN_PERCENT)
    }

    fn firmware(&self) -> String {
        self.info.firmware.clone().unwrap_or_default()
    }
}

impl<I: HidIo> Device for Hydro<I> {
    fn facts(&self) -> candela_core::Facts {
        // Every one of them reads its coolant's temperature.
        candela_core::Facts { coolant: true, ..Default::default() }
    }

    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn warning(&self) -> Option<String> {
        let text = match self.link.heard.map(|(s, _)| s.code)? {
            code::PUMP_FAULT => PUMP_FAULT,
            code::SENSOR_FAULT => SENSOR_FAULT,
            code::OTHER => OTHER_FAULT,
            _ => return None,
        };
        Some(text.into())
    }

    fn warning_weight(&self) -> Weight {
        match self.link.heard.map(|(s, _)| s.code) {
            Some(code::PUMP_FAULT) => Weight::PumpFault,
            _ => Weight::Hint,
        }
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::live(MAX_FPS).with_keepalive(KEEPALIVE);
        if self.link.heard.is_some_and(|(s, _)| s.code == code::SAVING) {
            caps = caps.with_note(NOTE_SAVING);
        }
        if !self.fans_allowed {
            caps = caps.with_note(format!(
                "Its firmware ({}) is older than 1.1.0, on which fan settings reach only the first fan: \
                 Candela shows its readings and doesn't set its fans or pump.",
                self.firmware()
            ));
        }
        if self.model.one_fan {
            caps = caps.with_note(NOTE_ONE_FAN);
        }
        if self.fans_allowed {
            caps = caps.with_note(NOTE_PUMP);
        }
        caps.with_note(NOTE_STOP).with_note(NOTE_ICUE)
    }

    /// Sets the cooler up again after a stop (it may have lost power: section 7.2),
    /// then the lighting setup; the fan settings go out again if fan control
    /// manages a fan.
    fn start(&mut self) -> DeviceResult<()> {
        if std::mem::take(&mut self.stopped) {
            self.lit = false;
            self.link.gate.forget_setup();
            (self.cooling_sent, self.cooling_unsure) = (None, false);
            self.polled = None;
            self.link.heard = None;
        }
        let r = self.poll_due().and_then(|()| self.light()).and_then(|()| {
            if self.managed.iter().any(|&m| m) {
                self.send_cooling(true)
            } else {
                Ok(())
            }
        });
        self.review();
        match r {
            // Another program kept the lock: the next frame sets it up.
            Ok(()) | Err(HydroError::Busy) => Ok(()),
            Err(e) => Err(self.failed(e)),
        }
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let total = self.total_leds();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!(
                "expected {total} colours, got {}",
                colors.len()
            )));
        }
        match self.light() {
            Ok(()) => {}
            Err(HydroError::Busy) => return Ok(()),
            Err(e) => return Err(self.failed(e)),
        }
        for (k, leds) in colors.chunks(LEDS_PER_MESSAGE).enumerate() {
            let data = message::colours(leds);
            if self.shown[k] == Some(data) {
                continue;
            }
            match self.link.exchange(channel::COLOURS + k as u8, &data) {
                Ok(_) => self.shown[k] = Some(data),
                Err(HydroError::Busy) => return Ok(()),
                Err(e) => return Err(self.failed(e)),
            }
        }
        self.upkeep()
    }

    fn forget_shown(&mut self) {
        self.shown = vec![None; usize::from(self.model.leds).div_ceil(LEDS_PER_MESSAGE)];
    }

    /// The status once a second, and the cooling settings when due.
    fn keepalive(&mut self) -> DeviceResult<()> {
        match self.light() {
            Ok(()) | Err(HydroError::Busy) => {}
            Err(e) => return Err(self.failed(e)),
        }
        self.upkeep()
    }

    fn options(&self) -> Vec<DeviceOption> {
        if !self.fans_allowed {
            return Vec::new();
        }
        let labels: Vec<&str> = PumpMode::ALL.iter().map(|m| m.label()).collect();
        vec![DeviceOption::choice(
            OPTION_PUMP,
            "Pump mode",
            "The pump's mode, from quiet to fastest. It goes out with the fan settings once fan control manages \
             one of this cooler's fans, and stays when Candela stops.",
            &labels,
            self.pump.label(),
            PumpMode::Balanced.label(),
        )]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        if let Some(mode) = value.as_str().and_then(PumpMode::from_label) {
            self.pump = mode;
        }
        // At once when Candela already sets the fans; else with the first settings.
        match self.send_cooling(false) {
            Ok(()) | Err(HydroError::Busy) => Ok(()),
            Err(e) => Err(self.failed(e)),
        }
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        // The emergency service rescues them with one round of the cooling messages
        // (`the_emergency_service_rescues_hy2_fans_and_the_pump_with_one_set`, and
        // `..._hy3_...`); on firmware that takes no fan settings they are left alone.
        (0..self.model.fan_channels())
            .map(|i| self.fan_channel(i))
            .map(|c| if self.fans_allowed { c.rescued_by_one_set() } else { c })
            .collect()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let i = self
            .fan_index(channel)
            .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))?;
        if !self.fans_allowed {
            return match set {
                FanSet::Release => Ok(()),
                _ => Err(DeviceError::Unsupported(format!(
                    "its firmware ({}) is older than 1.1.0: Candela doesn't set its fans",
                    self.firmware()
                ))),
            };
        }
        match set {
            FanSet::Duty(d) => {
                let duty = self.fan_channel(i).clamp(d);
                self.fans[i] = Some(FanMode::Held(message::duty_byte(duty)));
                self.managed[i] = true;
            }
            // No command brings the cooler's own settings back: Candela's curve,
            // which the cooler runs by itself.
            FanSet::Hardware => {
                self.fans[i] = Some(FanMode::Curve);
                self.managed[i] = true;
            }
            // The cooler keeps what it has; the exit setting came just before.
            FanSet::Release => self.managed[i] = false,
        }
        match self.send_cooling(false) {
            Ok(()) => Ok(()),
            // The next round sends it, unless there is none: the service asks again then.
            Err(HydroError::Busy) if set != FanSet::Release => Ok(()),
            Err(e) => Err(self.failed(e)),
        }
    }

    /// The emergency service's rescue, on a cooler that was only opened (its status
    /// request went out): the cooling messages once, as normal operation sends them
    /// (on HY3 the third fan's first), with every fan at full speed, or on Candela's
    /// curve the cooler runs where its entry hands it back, and the pump in its
    /// fastest mode, extreme. Every message carries the pump and its fans, so the
    /// fans not asked for (a release among them) get full speed too, and the pump
    /// extreme: never slower than what they may have had. A fan an earlier call
    /// gave something keeps it. A fan's result is the cooler's answer to the message
    /// that carries it. Nothing is let go of afterwards: the cooler keeps these
    /// settings by itself until it loses power (section 7.2), and a release would
    /// only note that fan control let go.
    fn rescue_fans(&mut self, sets: &[(String, FanSet)]) -> Vec<(String, DeviceResult<()>)> {
        if !self.fans_allowed {
            let why = DeviceError::Unsupported(format!(
                "its firmware ({}) is older than 1.1.0: Candela doesn't set its fans",
                self.firmware()
            ));
            return sets.iter().map(|(c, _)| (c.clone(), Err(why.clone()))).collect();
        }
        let mut asked: [Option<FanMode>; 3] = [None; 3];
        let mut which = Vec::with_capacity(sets.len());
        for (channel, set) in sets {
            let i = self.fan_index(channel);
            if let Some(i) = i {
                match *set {
                    FanSet::Duty(d) => {
                        let duty = self.fan_channel(i).clamp(d);
                        asked[i] = Some(FanMode::Held(message::duty_byte(duty)));
                    }
                    FanSet::Hardware => asked[i] = Some(FanMode::Curve),
                    FanSet::Release => {}
                }
            }
            which.push(i);
        }
        let full = FanMode::Held(message::duty_byte(100.0));
        let n = self.model.fan_channels();
        for (fan, asked) in self.fans.iter_mut().zip(asked).take(n) {
            *fan = asked.or(*fan).or(Some(full));
        }
        self.pump = PumpMode::Extreme;
        self.managed = [false; 3];
        let messages = self.cooling_messages();
        let mut answered: Vec<(u8, DeviceResult<()>)> = Vec::with_capacity(messages.len());
        for (ch, data) in &messages {
            let r = self.link.exchange(*ch, data).map(drop).map_err(DeviceError::from);
            let gone = matches!(r, Err(DeviceError::Disconnected));
            answered.push((*ch, r));
            if gone {
                break;
            }
        }
        if answered.len() == messages.len() && answered.iter().all(|(_, r)| r.is_ok()) {
            (self.cooling_sent, self.cooling_unsure) = (Some((messages, Instant::now())), false);
        } else {
            self.cooling_unsure = true;
        }
        self.review();
        sets.iter()
            .zip(which)
            .map(|((id, _), i)| {
                let r = match i {
                    None => Err(DeviceError::Unsupported(format!("no fan channel {id}"))),
                    Some(i) => {
                        // The third fan's message carries fan 3 on HY3, the main one
                        // the others; one not sent: the cooler went away before it.
                        let ch = if i == 2 { channel::MAP_2 } else { channel::CONTROL };
                        answered
                            .iter()
                            .find(|(c, _)| *c == ch)
                            .map_or(Err(DeviceError::Disconnected), |(_, r)| r.clone())
                    }
                };
                (id.clone(), r)
            })
            .collect()
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        // A failed read shows as missing readings.
        let _ = self.upkeep();
        let status = self.fresh_status();
        (0..self.model.fan_channels())
            .map(|i| {
                let seen = status.map(|s| s.fans[i]);
                let sent = match self.fans[i] {
                    Some(FanMode::Held(d)) if self.managed[i] => Some(message::duty_percent(d)),
                    _ => None,
                };
                FanReading::new(
                    format!("fan{}", i + 1),
                    seen.map(|f| u32::from(f.rpm)),
                    seen.map(|f| message::duty_percent(f.duty)).or(sent),
                )
            })
            .collect()
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let _ = self.upkeep();
        let Some(s) = self.fresh_status() else {
            return Vec::new();
        };
        let id = &self.info.id;
        let hardware = &self.info.name;
        let mut out = Vec::new();
        if s.code != code::SENSOR_FAULT && LIQUID_RANGE.contains(&s.liquid) {
            out.push(SensorReading::new(
                format!("{id}/liquid"),
                hardware.clone(),
                SensorKind::Temperature,
                "Liquid temperature",
                f64::from(s.liquid),
            ));
        }
        let pump = if s.code == code::PUMP_FAULT {
            "Pump (the cooler reports a fault)"
        } else {
            "Pump"
        };
        out.push(SensorReading::new(
            format!("{id}/pump"),
            hardware.clone(),
            SensorKind::Fan,
            pump,
            f64::from(s.pump_rpm),
        ));
        out
    }

    /// The lighting is left as it is (the cooler keeps the last colours until it
    /// loses power; its own effect is never set up). Fans fan control still
    /// manages, with no exit setting given, go to Candela's curve (section 7.2).
    fn stop(&mut self) -> DeviceResult<()> {
        self.stopped = true;
        let still: Vec<usize> = (0..3).filter(|&i| self.managed[i]).collect();
        if still.is_empty() || !(self.cooling_sent.is_some() || self.cooling_unsure) {
            self.managed = [false; 3];
            return Ok(());
        }
        for i in still {
            self.fans[i] = Some(FanMode::Curve);
            self.managed[i] = false;
        }
        self.send_cooling(false).map_err(DeviceError::from)
    }
}

/// Opens the cooler (section 7.2): a status request, after which its firmware
/// decides whether Candela may set its fans.
pub(crate) fn connect<I: HidIo>(
    io: I,
    model: &'static Model,
    meta: Meta,
    guard: Guard,
    timing: Timing,
) -> Result<Hydro<I>, String> {
    let mut link = Link::new(io, guard, Gate::new(model), timing);
    let status = link
        .exchange(channel::CONTROL, &message::status_request())
        .map_err(|e| {
            format!(
                "Corsair {}: no answer to the status request: {}",
                model.name,
                DeviceError::from(e)
            )
        })?;
    let (major, minor, patch) = status.firmware;
    let fans_allowed = status.firmware >= FIRMWARE_FOR_FANS;
    link.gate.allow_cooling(fans_allowed);
    let info = DeviceInfo {
        id: meta.id,
        name: format!("Corsair {}", model.name),
        vendor: "Corsair".to_string(),
        kind: DeviceKind::Cooler,
        driver: DRIVER.to_string(),
        location: meta.location,
        serial: None,
        firmware: Some(format!("{major}.{minor}.{patch}")),
        product: None,
    };
    let mut hydro = Hydro {
        link,
        model,
        info,
        zones: layout(model),
        fans_allowed,
        fans: [None; 3],
        managed: [false; 3],
        pump: PumpMode::Balanced,
        cooling_sent: None,
        cooling_unsure: false,
        shown: Vec::new(),
        lit: false,
        polled: None,
        poll_error: None,
        stopped: false,
        reported: code::FINE,
    };
    hydro.forget_shown();
    hydro.review();
    Ok(hydro)
}

/// Opens a cooler that detection matched.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    let model = match models::admit(
        info.vendor_id(),
        info.product_id(),
        (info.usage_page(), info.usage()),
        entry,
    ) {
        Ok(m) => m,
        Err(e) => return (Err(e), Vec::new()),
    };
    let io = match hid_util::open_device(api, info) {
        Ok(io) => io,
        Err(e) => return (Err(e), Vec::new()),
    };
    let meta = Meta {
        // No serial number: the USB port tells twins apart (section 2).
        id: hid_util::port_id(DRIVER, info),
        location: info.path().to_string_lossy().into_owned(),
    };
    match connect(io, model, meta, Guard::new(), Timing::REAL) {
        Ok(hydro) => (Ok(Box::new(hydro) as Box<dyn Device>), Vec::new()),
        Err(e) => (Err(e), Vec::new()),
    }
}

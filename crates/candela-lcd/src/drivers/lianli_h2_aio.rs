//! The pump and three fans of the HydroShift II LCD Circle (`1cbe:a021`) and Square
//! (`1cbe:a034`), and its coolant temperature, over the USB connection they share with
//! the AIO's screen ([`super::lianli_usb_link`], [`super::lianli_usb_lcd`]).
//!
//! **Experimental**, untested on real hardware. Ported from lian-li-linux
//! (<https://github.com/sgtaziz/lian-li-linux>, commit 09b7ffecc8; Copyright (c) 2026
//! sgtaziz, MIT licence, see the NOTICE file of this crate):
//! `crates/lianli-devices/src/winusb/h2_aio.rs` (the wake-up, GetH2Params and its
//! reply, SyncPumpFan with the pump's speed tables and its pacing), the packets of
//! `crates/lianli-devices/src/crypto.rs`, and from
//! `crates/lianli-devices/src/winusb/lcd/core.rs` the readings' interval while the
//! screen streams (`STREAM_TELEMETRY_INTERVAL`). Candela's own: the fan channels.
//!
//! # Pump and fans
//!
//! One command, SyncPumpFan, sets the pump and the three fans together:
//! - the pump as a speed: Candela's percent is of its top speed (2500 rpm on the
//!   Circle, 3200 on the Square), never below lian-li-linux's floor of 1600 rpm (64 %
//!   on the Circle, 50 % on the Square). The speed goes out as the PWM value of
//!   lian-li-linux's tables, and the allow-list refuses any slower one;
//! - the fans as 0-255; Candela keeps them at 10 % or more.
//!
//! So a channel the user hasn't put under Candela's control runs at full speed while
//! another one is. No channel can be handed back: a released one keeps its exit speed
//! (the duty the service sends right before the release; full speed without one).
//! When the last channel is given up, and when Candela stops, one last command carries
//! those values (full speed for a channel still managed, never a curve's value), and
//! Candela waits for its reply; while the screen streams it waits up to 5 s for room in
//! the screen's buffer. What the AIO does once the commands stop isn't known (third
//! check).
//!
//! The emergency service rescues the four channels on an AIO it opened afresh
//! (`rescue_fans` here) with the smallest sequence of `docs/research/lianli.md` (third
//! check, T.8): the wake-up below, sent again at each try until the AIO answers it (it
//! ends the screen's own playback); the readings, until a reply of their kind comes;
//! then the last command, the pump at its top speed and the three fans at 255, and its
//! reply. Each try goes on from what worked, and one that spent more than 5 s on the
//! wake-up stops after it, so a try ends within about 10 s. No channel can be handed
//! back, so this is always full speed, also for a channel the emergency service didn't
//! ask for. Nothing is released after it: a release would send the same command, and
//! nothing is left set or owed. It goes out once, as at Candela's own stop (T.8 would
//! repeat it every 3.6 s): whether the AIO keeps it or takes its own control back isn't
//! known, and neither is slower than what the crash left. Candela's radio doesn't run
//! in that process, so the radio check below finds nothing: a cooler also bound to an
//! L-Wireless controller gets the command by cable (whether it obeys the cable then
//! isn't known), and full speed by radio from the wireless driver's own rescue.
//!
//! Without a stream on the screen the command goes out as lian-li-linux sends it: when
//! a value moves by 8 (of 255) or more or rises to full speed, and otherwise every
//! 3.6 s, because the firmware wedges under frequent writes and, by lian-li-linux's
//! word, falls back to its own control after a few seconds without one (no other
//! source says so). Candela also keeps one second between two,
//! except for a rise to full speed.
//!
//! While the screen streams, a command landing on a full screen buffer can hang the
//! panel, so every call hands the latest values to the connection, which holds them
//! and sends them as lian-li-linux's rule allows: at a buffer level of at most 1 (at
//! most 3 once they have waited 3 s), and at least 3.6 s after the last command, a
//! rise to full speed included. The screen sends them between its frames too, and
//! gives them a window when they wait too long ([`super::lianli_usb_link`]). Values
//! still held when the stream ends go out at the next call, paced as without a
//! stream.
//!
//! The speeds and the coolant temperature come from GetH2Params while Candela sets a
//! channel: one exchange serves both readings for 300 ms, and a reply meant for
//! another command gets a second try. While the screen streams, at most one exchange
//! every 2.31 s (L-Connect's rate, at any buffer level), one write with a second,
//! short read for a reply queued behind another command's; the readings in between
//! are the last ones.
//!
//! # Ring light
//!
//! Candela doesn't drive the 24-LED ring: it shows the AIO's own lighting. Its only
//! lighting command, PushRgbData, uploads a loop that the AIO then plays by itself,
//! and no source shows whether the AIO keeps that loop after a power cut. Candela
//! leaves out a lighting command that may be stored until that is known, and each
//! upload would also take the panel off USB for 3 to 8 s. The open question, for
//! testers: does a loop uploaded by L-Connect survive a full power cut (the PSU
//! switched off)? If it doesn't, the ring can be added back. The allow-list refuses
//! PushRgbData.
//!
//! # Wake-up
//!
//! After the screen's own playback the AIO ignores these commands until StopPlay,
//! StopClock and GetVer, 150 ms apart, arm it again. Candela sends them before its
//! first command unless the screen driver's start-up already did, and never while the
//! screen streams. They count as taken only when they went out and the AIO answered:
//! otherwise Candela sends them again 30 s later at the earliest. They are also due
//! again when the USB handle was reopened or the PC woke.
//!
//! Nothing is stored on the AIO.
//!
//! # Cable and radio
//!
//! The readings' reply carries the cooler's radio address (bytes 22 to 27; zeros:
//! none). While Candela's L-Wireless driver drives a cooler with that address, nothing
//! more goes out by cable: no speeds, no readings, no last command, and the cable shows
//! no channels of its own (third check). The address comes with the first readings
//! after the AIO was opened, so the wake-up and one GetH2Params go out by cable before
//! it is known.

use super::lianli_aio_lighting::SupportedLighting;
use super::lianli_crypto::{CMD_GET_H2_PARAMS, PacketBuilder};
use super::lianli_usb_lcd;
use super::lianli_usb_link::{
    self, CONTROL_WRITE, EP_IN, EP_OUT, Kind, Link, LinkIo, PUMP_MAX_RPM_CIRCLE,
    PUMP_MAX_RPM_SQUARE, PUMP_MIN_RPM, REPLY_LEN,
};
use crate::clock::{Clock, SystemClock};
use crate::transport::usb::NusbBulk;
use crate::transport::{BulkIo, stable_tail};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, FanChannel,
    FanReading, FanSet, OutputMode, Resend, Rgb, SensorKind, SensorReading, SleepLighting,
    ZoneInfo,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The driver of Lian Li's AIO lighting and cooling ([`super::lianli_aio_lighting`]).
pub const DRIVER: &str = super::lianli_aio_lighting::DRIVER;

const HOLDERS: &str = "L-Connect 3 or lian-li-linux may hold the AIO; quit it and retry";

const fn entry(pid: u16, name: &'static str) -> SupportedLighting {
    SupportedLighting {
        driver: DRIVER,
        vendor: "Lian Li",
        name,
        vid: 0x1CBE,
        pid,
        usb_bulk: true,
        hid_interface: None,
        experimental: true,
    }
}

/// The AIOs whose pump and fans Candela drives.
pub const SUPPORTED: &[SupportedLighting] = &[
    entry(0xA021, "HydroShift II LCD Circle cooler"),
    entry(0xA034, "HydroShift II LCD Square cooler"),
];

/// Channel ids.
pub const PUMP: &str = "pump";
pub const FANS: [&str; 3] = ["fan1", "fan2", "fan3"];
/// The fans' minimum in percent.
const FAN_MIN: f32 = 10.0;
const FULL: u8 = 255;
/// A value this far (of 255) from the one sent goes out at once.
const DEADBAND: u8 = 8;
/// Unchanged values go out again this often.
const REFRESH: Duration = Duration::from_millis(3_600);
/// The least time between two commands without a stream, unless something rises to
/// full speed.
const MIN_GAP: Duration = Duration::from_secs(1);
/// GetH2Params' and the wake-up's reply wait.
const REPLY_WAIT: Duration = Duration::from_secs(2);
/// While the screen streams: GetH2Params' second read, for a reply queued behind
/// another command's.
const STREAM_SECOND_READ: Duration = Duration::from_millis(200);
/// A reading serves both the fan and the sensor readings this long.
const PARAMS_TTL: Duration = Duration::from_millis(300);
/// While the screen streams, GetH2Params goes out at most this often: L-Connect asks
/// every seventh tick of its 330 ms loop (lian-li-linux's
/// `STREAM_TELEMETRY_INTERVAL`).
const STREAM_PARAMS_INTERVAL: Duration = Duration::from_millis(2_310);
/// Older readings aren't shown.
const PARAMS_MAX_AGE: Duration = Duration::from_secs(5);
/// A command the screen's buffer rule has kept back this long is a fan error: by
/// lian-li-linux's word the AIO is on its own control by then.
const HELD_TOO_LONG: Duration = Duration::from_secs(15);
/// A wake-up the AIO didn't answer is tried again no sooner than this (each try may
/// take 6 s).
const WAKE_RETRY: Duration = Duration::from_secs(30);
/// The pause after each wake-up command.
const WAKE_STEP: Duration = Duration::from_millis(150);
/// How long the last command may wait for room in the screen's buffer (the rule lets
/// one out at the latest about 3.6 s after the one before).
const LAST_WAIT: Duration = Duration::from_secs(5);
/// How often it looks meanwhile.
const LAST_STEP: Duration = Duration::from_millis(100);
/// A rescue's try that spent this long on the wake-up stops after it: the readings (up
/// to about 4.4 s) and the last command (about 0.5 s) follow at the next try, so a try
/// ends within about 10 s.
const RESCUE_WAKE_LIMIT: Duration = Duration::from_secs(5);

const NO_HAND_BACK: &str = "the AIO can't take a channel back: it keeps a speed of Candela's";

const NOTE_RING: &str = "The ring light shows the AIO's own lighting: Candela doesn't drive \
    it. The AIO plays a loop uploaded to it, and whether it keeps that loop after a power \
    cut isn't known yet.";
const NOTE_COOLING: &str = "Pump and fans: nothing is sent, and the AIO isn't opened for them, \
    until you choose a mode in Fan control. One command carries the pump and all three fans, \
    so a channel you leave to the AIO runs at full speed while Candela sets another one. The \
    pump never runs below 1600 rpm. No channel can be handed back to the AIO: when Candela \
    lets go of the last one, and when it stops, one last command leaves each at its exit \
    speed (full speed without one), and Candela waits for the AIO's answer. What the AIO does \
    once the commands stop isn't known.";
const NOTE_RADIO: &str = "While Candela drives this cooler through an L-Wireless controller, \
    nothing is sent by cable and its channels are shown on the wireless device only.";
const NOTE_STREAM: &str = "While the screen shows live pictures, a new speed can take about 4 s \
    to reach the AIO: it takes the command only while the screen's buffer has room, at most \
    every 3.6 s. The speeds and the coolant temperature are read every 2.3 s then.";
const NOTE_WAKE: &str = "The first command stops the screen's own video playback, which the AIO \
    needs before it takes these commands. Don't run L-Connect 3 or lian-li-linux at the same \
    time.";

/// GetH2Params' reply: the coolant temperature, the pump's and fans' speeds, and the
/// cooler's radio address (zeros: none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Params {
    coolant: u8,
    pump_rpm: u16,
    fan_rpm: [u16; 3],
    radio: [u8; 6],
}

/// Byte 0 echoes GetH2Params; any other reply belongs to another command.
fn parse_params(reply: &[u8]) -> Option<Params> {
    if reply.len() < 32 || reply[0] != CMD_GET_H2_PARAMS {
        return None;
    }
    let be = |i: usize| u16::from_be_bytes([reply[i], reply[i + 1]]);
    Some(Params {
        coolant: reply[13],
        pump_rpm: be(20),
        fan_rpm: [be(14), be(16), be(18)],
        radio: std::array::from_fn(|i| reply[22 + i]),
    })
}

/// GetH2Params as lian-li-linux asks for it. Without a stream: up to two exchanges, a
/// reply meant for another command getting a second try. While the screen streams:
/// one write, and a second, short read for a reply queued behind another command's.
fn ask_params(
    io: &mut LinkIo,
    builder: &mut PacketBuilder,
    streaming: bool,
) -> DeviceResult<Params> {
    let mut last = DeviceError::Timeout;
    for attempt in 0..2 {
        if attempt == 0 || !streaming {
            io.write(&builder.get_h2_params(), CONTROL_WRITE)?;
        }
        let wait = if attempt > 0 && streaming {
            STREAM_SECOND_READ
        } else {
            REPLY_WAIT
        };
        let mut buf = [0u8; REPLY_LEN];
        match io.read(&mut buf, wait) {
            Ok(n) => {
                if let Some(p) = parse_params(&buf[..n]) {
                    // Without this the panel stops taking writes after about 40 s.
                    io.read_flush();
                    return Ok(p);
                }
                if !streaming {
                    io.read_flush();
                }
                last = DeviceError::Protocol(format!(
                    "a reply to command {:#04x} instead of the readings",
                    buf[0]
                ));
            }
            Err(e) => {
                last = e;
                if streaming {
                    break;
                }
            }
        }
    }
    if streaming {
        io.read_flush();
    }
    Err(last)
}

fn pump_max_rpm(square: bool) -> u16 {
    if square {
        PUMP_MAX_RPM_SQUARE
    } else {
        PUMP_MAX_RPM_CIRCLE
    }
}

/// lian-li-linux's speed tables: the PWM value for a pump speed (lower is faster).
fn rpm_to_pwm(square: bool, rpm: u16) -> u16 {
    let r = f32::from(rpm.clamp(PUMP_MIN_RPM, pump_max_rpm(square)));
    let pwm = if square {
        if r <= 1800.0 {
            1590.0 - (r - 1600.0) * 0.95
        } else if r <= 2000.0 {
            1400.0 - (r - 1800.0)
        } else if r <= 2200.0 {
            1200.0 - (r - 2000.0)
        } else if r <= 2400.0 {
            1000.0 - (r - 2200.0)
        } else if r <= 2600.0 {
            800.0 - (r - 2400.0)
        } else if r <= 2800.0 {
            580.0 - (r - 2600.0) * 1.11
        } else if r <= 3000.0 {
            330.0 - (r - 2800.0) * 1.2
        } else {
            90.0 - (r - 3000.0) * 0.45
        }
    } else if r < 1720.0 {
        1500.0 - (r - 1600.0) * 1.625
    } else if r < 1870.0 {
        1300.0 - (r - 1720.0) * 2.0
    } else if r < 2000.0 {
        1000.0 - (r - 1870.0) * 1.23
    } else if r < 2300.0 {
        840.0 - (r - 2000.0) * 2.0
    } else if r < 2400.0 {
        240.0 - (r - 2300.0) * 1.8
    } else {
        60.0 - (r - 2400.0) * 0.5
    };
    pwm.round() as u16
}

/// lian-li-linux's pump duty (0 at the floor, 255 at full speed) as PWM.
fn duty_to_pwm(square: bool, duty: u8) -> u16 {
    let span = f32::from(pump_max_rpm(square) - PUMP_MIN_RPM);
    let rpm = f32::from(PUMP_MIN_RPM) + f32::from(duty) / 255.0 * span;
    rpm_to_pwm(square, rpm.round() as u16)
}

/// Candela's pump percent (of top speed) as lian-li-linux's duty. Not-a-number counts
/// as full speed.
fn pump_duty(square: bool, percent: f32) -> u8 {
    let max = f32::from(pump_max_rpm(square));
    let floor = f32::from(PUMP_MIN_RPM);
    let percent = if percent.is_nan() { 100.0 } else { percent };
    let rpm = (percent / 100.0 * max).clamp(floor, max);
    ((rpm - floor) / (max - floor) * 255.0).round() as u8
}

/// The percent of top speed a pump duty stands for.
fn pump_percent(square: bool, duty: u8) -> f32 {
    let max = f32::from(pump_max_rpm(square));
    let floor = f32::from(PUMP_MIN_RPM);
    (floor + f32::from(duty) / 255.0 * (max - floor)) / max * 100.0
}

/// A fan percent as 0-255, at least [`FAN_MIN`]. Not-a-number counts as full speed.
fn fan_duty(percent: f32) -> u8 {
    let percent = if percent.is_nan() {
        100.0
    } else {
        percent.clamp(FAN_MIN, 100.0)
    };
    (percent / 100.0 * 255.0).round() as u8
}

/// lian-li-linux's `pwm_refresh_due`: a value moved by [`DEADBAND`] or more or rose to
/// full speed, or [`REFRESH`] has passed.
fn refresh_due(elapsed: Duration, before: [u8; 4], after: [u8; 4]) -> bool {
    let changed = |b: u8, a: u8| b.abs_diff(a) >= DEADBAND || (a == FULL && b != FULL);
    elapsed >= REFRESH || before.iter().zip(after).any(|(&b, a)| changed(b, a))
}

fn rises_to_full(before: [u8; 4], after: [u8; 4]) -> bool {
    before
        .iter()
        .zip(after)
        .any(|(&b, a)| a == FULL && b != FULL)
}

/// Why nothing may go out by cable to the cooler with this radio address: `Some` while
/// Candela's L-Wireless driver drives it.
type Radio = Box<dyn Fn(&[u8; 6]) -> Option<&'static str> + Send>;

/// An open HydroShift II's pump and fans.
pub struct H2Aio {
    info: DeviceInfo,
    square: bool,
    clock: Arc<dyn Clock>,
    /// Opens the AIO's connection, or joins the screen's.
    connect: Box<dyn FnMut() -> DeviceResult<Arc<Link>> + Send>,
    link: Option<Arc<Link>>,
    builder: PacketBuilder,
    /// What Candela sets (pump, fans 1-3), as lian-li-linux's duties; `None` for a
    /// channel it doesn't manage.
    targets: [Option<u8>; 4],
    /// What a released channel was left at: its exit speed.
    exits: [Option<u8>; 4],
    /// A duty came for the channel since the last readings. The service sends the exit
    /// speed right before the release, in one go: a release finds it here.
    fresh: [bool; 4],
    /// A channel was set since the last command that was answered as the last one: one
    /// is owed ([`Self::send_last`]).
    owed: bool,
    /// The cooler's radio address from the readings (zeros: none); `None` until read.
    address: Option<[u8; 6]>,
    radio: Radio,
    params: Option<(Instant, Params)>,
    /// When GetH2Params last went out.
    asked: Option<Instant>,
    /// When the wake-up last failed.
    wake_failed: Option<Instant>,
}

impl H2Aio {
    fn new(
        info: DeviceInfo,
        square: bool,
        clock: Arc<dyn Clock>,
        connect: impl FnMut() -> DeviceResult<Arc<Link>> + Send + 'static,
        radio: Radio,
    ) -> Self {
        Self {
            info,
            square,
            builder: PacketBuilder::new(clock.clone()),
            clock,
            connect: Box::new(connect),
            link: None,
            targets: [None; 4],
            exits: [None; 4],
            fresh: [false; 4],
            owed: false,
            address: None,
            radio,
            params: None,
            asked: None,
            wake_failed: None,
        }
    }

    fn managed(&self) -> bool {
        self.targets.iter().any(Option::is_some)
    }

    /// The four values that go out: a released channel at its exit speed, one never
    /// set at full speed.
    fn values(&self) -> [u8; 4] {
        std::array::from_fn(|i| self.targets[i].or(self.exits[i]).unwrap_or(FULL))
    }

    /// The last command's values: each released channel at its exit speed, any other
    /// at full speed (never a curve's value).
    fn last_values(&self) -> [u8; 4] {
        std::array::from_fn(|i| match self.targets[i] {
            Some(_) => FULL,
            None => self.exits[i].unwrap_or(FULL),
        })
    }

    /// Why nothing may go out by cable: Candela's radio drives this cooler (by the
    /// address its readings gave).
    fn by_radio(&self) -> Option<&'static str> {
        self.address
            .filter(|a| *a != [0; 6])
            .and_then(|a| (self.radio)(&a))
    }

    /// The radio drives it: nothing held goes out, and no last command is owed.
    fn give_way(&mut self, link: &Link) {
        link.lock().forget_cooling();
        self.owed = false;
    }

    /// The last command (third check): the values of [`Self::last_values`], sent, and
    /// answered. Without a stream it goes out at once, a second after the one before at
    /// the earliest; while the screen streams it is held and goes out as the buffer
    /// rule allows, from here or between the screen's frames, waiting up to
    /// [`LAST_WAIT`] (then it stays held, still owed).
    fn send_last(&mut self) -> DeviceResult<()> {
        let link = self.link()?;
        if let Some(why) = self.by_radio() {
            self.give_way(&link);
            return Err(DeviceError::Unsupported(why.into()));
        }
        self.wake(&link);
        let values = self.last_values();
        let pump_pwm = duty_to_pwm(self.square, values[0]);
        let packet = self
            .builder
            .sync_pump_fan(pump_pwm, [values[1], values[2], values[3]]);
        let deadline = self.clock.now() + LAST_WAIT;
        let mut held = false;
        let answered = loop {
            let now = self.clock.now();
            let mut io = link.lock();
            if !io.streaming() {
                let gap = io.cooling_sent().map_or(Duration::ZERO, |(at, _)| {
                    MIN_GAP.saturating_sub(now.saturating_duration_since(at))
                });
                if gap.is_zero() {
                    break io.send_cooling(&packet, values)?;
                }
                drop(io);
                self.clock.sleep(gap);
                continue;
            }
            if held && !io.cooling_held() {
                // The screen sent it between its frames.
                break io.cooling_answered() && io.cooling_sent().is_some_and(|(_, v)| v == values);
            }
            if !held {
                io.hold_cooling(packet.clone(), values);
                held = true;
            }
            if io.flush_cooling()? {
                break io.cooling_answered();
            }
            if now >= deadline {
                return Err(DeviceError::Protocol(
                    "the screen's buffer leaves no room for the last pump and fan command; it \
                     goes out when there is"
                        .into(),
                ));
            }
            drop(io);
            self.clock.sleep(LAST_STEP);
        };
        tracing::debug!(
            "{}: last command: pump PWM {pump_pwm}, fans {:?}, answered: {answered}",
            self.info.name,
            &values[1..]
        );
        if !answered {
            return Err(DeviceError::Protocol(
                "the AIO didn't answer the last pump and fan command".into(),
            ));
        }
        self.owed = false;
        Ok(())
    }

    /// The shared connection, opened or joined on first use.
    fn link(&mut self) -> DeviceResult<Arc<Link>> {
        if let Some(link) = &self.link {
            if link.is_gone() {
                self.link = None;
                return Err(DeviceError::Disconnected);
            }
            return Ok(link.clone());
        }
        let link = (self.connect)()?;
        if link.is_gone() {
            return Err(DeviceError::Disconnected);
        }
        // Bound to a controller or not: read again on a new connection.
        self.address = None;
        self.link = Some(link.clone());
        Ok(link)
    }

    /// StopPlay, StopClock and GetVer, unless the screen's start-up already sent them
    /// on this connection, and never while the screen streams (its start-up did).
    /// Failures are only logged, as lian-li-linux's, and tried again after
    /// [`WAKE_RETRY`].
    fn wake(&mut self, link: &Link) {
        let now = self.clock.now();
        if link.armed()
            || self
                .wake_failed
                .is_some_and(|at| now.saturating_duration_since(at) < WAKE_RETRY)
        {
            return;
        }
        self.send_wake(link);
    }

    /// StopPlay, StopClock and GetVer, 150 ms apart; whether the AIO took them (they
    /// went out and it answered). Nothing while the screen streams.
    fn send_wake(&mut self, link: &Link) -> bool {
        let (mut written, mut answered) = (true, false);
        let commands = [
            self.builder.stop_play(),
            self.builder.stop_clock(),
            self.builder.get_ver(),
        ];
        for packet in &commands {
            {
                let mut io = link.lock();
                if io.streaming() {
                    return false;
                }
                match io.write(packet, CONTROL_WRITE) {
                    Ok(()) => answered |= io.reply(REPLY_WAIT).is_some(),
                    Err(e) => {
                        written = false;
                        tracing::debug!("{}: wake-up command failed: {e}", self.info.name);
                    }
                }
            }
            self.clock.sleep(WAKE_STEP);
        }
        if written && answered {
            self.wake_failed = None;
            link.set_armed();
            true
        } else {
            tracing::warn!("{}: the AIO didn't take the wake-up commands", self.info.name);
            self.wake_failed = Some(self.clock.now());
            false
        }
    }

    /// Sends the four values when due, or while the screen streams hands them to the
    /// connection (see the module docs).
    fn sync_cooling(&mut self) -> DeviceResult<()> {
        if !self.managed() {
            // Only a release of the last channel lets go, with the last command.
            return Ok(());
        }
        let link = self.link()?;
        if self.by_radio().is_none() {
            self.wake(&link);
            // The radio address comes with the readings (which an AIO that didn't
            // take the wake-up won't answer).
            if self.address.is_none()
                && link.armed()
                && let Ok(Some(p)) = self.read_params()
            {
                self.params = Some((self.clock.now(), p));
            }
        }
        if let Some(why) = self.by_radio() {
            self.give_way(&link);
            return Err(DeviceError::Unsupported(why.into()));
        }
        let values = self.values();
        let pump_pwm = duty_to_pwm(self.square, values[0]);
        let packet = self
            .builder
            .sync_pump_fan(pump_pwm, [values[1], values[2], values[3]]);
        let mut io = link.lock();
        if io.streaming() {
            io.hold_cooling(packet, values);
            if !io.flush_cooling()? && io.cooling_waited().is_some_and(|w| w >= HELD_TOO_LONG) {
                return Err(DeviceError::Protocol(
                    "the screen's buffer leaves no room for the pump and fan command".into(),
                ));
            }
            return Ok(());
        }
        // Values held while the screen streamed are owed: the latest ones go out as
        // soon as the pacing allows.
        let held = io.cooling_held();
        if let Some((at, before)) = io.cooling_sent() {
            let elapsed = self.clock.now().saturating_duration_since(at);
            let due = held || refresh_due(elapsed, before, values);
            if !due || (elapsed < MIN_GAP && !rises_to_full(before, values)) {
                if held {
                    io.hold_cooling(packet, values);
                }
                return Ok(());
            }
        }
        io.send_cooling(&packet, values)?;
        tracing::debug!(
            "{}: pump PWM {pump_pwm}, fans {:?}",
            self.info.name,
            &values[1..]
        );
        Ok(())
    }

    /// While Candela sets a channel: the values of the last SyncPumpFan that went
    /// out, also one the screen sent.
    fn sent(&self) -> Option<[u8; 4]> {
        if !self.managed() {
            return None;
        }
        let (_, values) = self.link.as_ref()?.lock().cooling_sent()?;
        Some(values)
    }

    /// One GetH2Params exchange; `Ok(None)` while the screen streams and the last one
    /// went out less than 2.31 s ago.
    fn read_params(&mut self) -> DeviceResult<Option<Params>> {
        let link = self.link()?;
        self.wake(&link);
        let mut io = link.lock();
        let streaming = io.streaming();
        let now = self.clock.now();
        if streaming
            && self
                .asked
                .is_some_and(|at| now.saturating_duration_since(at) < STREAM_PARAMS_INTERVAL)
        {
            return Ok(None);
        }
        self.asked = Some(now);
        let params = ask_params(&mut io, &mut self.builder, streaming)?;
        self.address = Some(params.radio);
        Ok(Some(params))
    }

    /// The readings: asked for while Candela sets a channel (one exchange serves for
    /// 300 ms; while the screen streams one at most every 2.31 s), otherwise only what
    /// is known and fresh.
    fn params(&mut self) -> Option<Params> {
        let now = self.clock.now();
        let fresh = |r: Option<(Instant, Params)>| {
            r.and_then(|(at, p)| (now.saturating_duration_since(at) < PARAMS_MAX_AGE).then_some(p))
        };
        let cached = self
            .params
            .is_some_and(|(at, _)| now.saturating_duration_since(at) < PARAMS_TTL);
        if cached || !self.managed() || self.by_radio().is_some() {
            return fresh(self.params);
        }
        match self.read_params() {
            Ok(Some(p)) => {
                self.params = Some((self.clock.now(), p));
                Some(p)
            }
            Ok(None) => fresh(self.params),
            Err(e) => {
                tracing::debug!("{}: no readings: {e}", self.info.name);
                fresh(self.params)
            }
        }
    }

    /// One try of the emergency service's rescue (see the module docs): the wake-up
    /// until the AIO took it, the readings until they came, then the last command,
    /// answered. What worked holds for the next try.
    fn rescue(&mut self) -> DeviceResult<()> {
        let began = self.clock.now();
        let link = self.link()?;
        if !link.armed() {
            if !self.send_wake(&link) {
                return Err(DeviceError::Protocol(
                    "the AIO hasn't answered the wake-up commands yet".into(),
                ));
            }
            if self.clock.now().saturating_duration_since(began) > RESCUE_WAKE_LIMIT {
                return Err(DeviceError::Protocol(
                    "the AIO was slow to answer the wake-up commands: the readings and the \
                     speeds follow at the next try"
                        .into(),
                ));
            }
        }
        if self.address.is_none() {
            let Some(p) = self.read_params()? else {
                return Err(DeviceError::Protocol(
                    "the screen streams: the readings follow at the next try".into(),
                ));
            };
            self.params = Some((self.clock.now(), p));
        }
        // No exit speed counts here: every value goes out at full speed. (The radio is
        // asked there too.)
        self.exits = [None; 4];
        self.send_last()
    }
}

impl Device for H2Aio {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    /// No LEDs: the ring light is left to the AIO (see the module docs).
    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            output: OutputMode::EffectsOnly,
            keepalive_ms: None,
            notes: Vec::new(),
        }
        .with_note("Experimental: not yet tested on real hardware.")
        .with_note(NOTE_RING)
        .with_note(NOTE_COOLING)
        .with_note(NOTE_RADIO)
        .with_note(NOTE_STREAM)
        .with_note(NOTE_WAKE)
    }

    fn start(&mut self) -> DeviceResult<()> {
        // Nothing to switch: Candela drives no lighting here.
        Ok(())
    }

    fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
        Ok(())
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    /// None while the radio drives the cooler: its wireless device shows them. None
    /// can be handed back (third check), so the service gives each an exit speed. The
    /// emergency service rescues all four with one set, the rescue of its own below
    /// (`the_emergency_service_rescues_pump_and_fans_with_one_set`).
    fn fan_channels(&self) -> Vec<FanChannel> {
        if self.by_radio().is_some() {
            return Vec::new();
        }
        let floor = f32::from(PUMP_MIN_RPM) / f32::from(pump_max_rpm(self.square)) * 100.0;
        let mut v = vec![
            FanChannel::pump(PUMP, "Pump", floor)
                .without_hand_back()
                .rescued_by_one_set(),
        ];
        for (i, id) in FANS.iter().enumerate() {
            v.push(
                FanChannel::fan(*id, format!("Fan {}", i + 1), 1)
                    .with_min_duty(FAN_MIN)
                    .without_hand_back()
                    .rescued_by_one_set(),
            );
        }
        v
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let idx = if channel == PUMP {
            0
        } else {
            1 + FANS
                .iter()
                .position(|id| *id == channel)
                .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))?
        };
        match set {
            FanSet::Duty(d) => {
                let value = if idx == 0 { pump_duty(self.square, d) } else { fan_duty(d) };
                self.targets[idx] = Some(value);
                self.exits[idx] = None;
                self.fresh[idx] = true;
                self.owed = true;
                self.sync_cooling()
            }
            FanSet::Hardware => Err(DeviceError::Unsupported(NO_HAND_BACK.into())),
            FanSet::Release => {
                if let Some(value) = self.targets[idx].take() {
                    // A duty right before the release is the exit speed; without one,
                    // full speed.
                    self.exits[idx] = Some(if self.fresh[idx] { value } else { FULL });
                }
                self.fresh[idx] = false;
                if self.managed() {
                    self.sync_cooling()
                } else if self.owed {
                    self.send_last()
                } else {
                    Ok(())
                }
            }
        }
    }

    /// The emergency service's rescue (see the module docs): every channel asked for a
    /// duty (full speed is all it asks for) gets the result of the one last command,
    /// which carries all four at full speed. None can be handed back.
    fn rescue_fans(&mut self, sets: &[(String, FanSet)]) -> Vec<(String, DeviceResult<()>)> {
        let mut done: Vec<(String, DeviceResult<()>)> = sets
            .iter()
            .map(|(channel, set)| {
                let result = match set {
                    _ if channel != PUMP && !FANS.contains(&channel.as_str()) => Err(
                        DeviceError::Unsupported(format!("no fan channel {channel}")),
                    ),
                    FanSet::Duty(_) => Ok(()),
                    _ => Err(DeviceError::Unsupported(NO_HAND_BACK.into())),
                };
                (channel.clone(), result)
            })
            .collect();
        if done.iter().any(|(_, r)| r.is_ok()) {
            let sent = self.rescue();
            for (_, result) in done.iter_mut().filter(|(_, r)| r.is_ok()) {
                *result = sent.clone();
            }
        }
        done
    }

    fn warning(&self) -> Option<String> {
        self.by_radio().map(String::from)
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        // A duty from now on is no exit speed any more.
        self.fresh = [false; 4];
        if self.by_radio().is_some() {
            return Vec::new();
        }
        let params = self.params();
        let sent = self.sent();
        let square = self.square;
        let duty = |i: usize| {
            sent.map(|v| {
                if i == 0 {
                    pump_percent(square, v[0])
                } else {
                    f32::from(v[i]) / 255.0 * 100.0
                }
            })
        };
        let mut v = vec![FanReading::new(
            PUMP,
            params.map(|p| u32::from(p.pump_rpm)),
            duty(0),
        )];
        for (i, id) in FANS.iter().enumerate() {
            let rpm = params.map(|p| u32::from(p.fan_rpm[i]));
            v.push(FanReading::new(*id, rpm, duty(i + 1)));
        }
        v
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        if self.by_radio().is_some() {
            return Vec::new();
        }
        self.params()
            .map(|p| {
                vec![SensorReading::new(
                    format!("{}/coolant", self.info.id),
                    self.info.name.clone(),
                    SensorKind::Temperature,
                    "Coolant",
                    f64::from(p.coolant),
                )]
            })
            .unwrap_or_default()
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none("Candela doesn't drive the ring light: it keeps the AIO's own lighting.")
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // The service releases its channels first, and the last release sends the last
        // command. Owed still (a release failed or never came): it goes out now, with
        // full speed for a channel still managed.
        if self.owed && self.link.is_some() {
            match self.send_last() {
                // (The radio drives it: nothing by cable.)
                Ok(()) | Err(DeviceError::Unsupported(_)) => {}
                Err(e) => return Err(e),
            }
        }
        self.targets = [None; 4];
        self.link = None;
        Ok(())
    }
}

impl Drop for H2Aio {
    fn drop(&mut self) {
        // Values still held must not go out for a cooler that is gone.
        if let Some(link) = &self.link {
            link.lock().forget_cooling();
        }
    }
}

/// The cooler of one matched USB device. Nothing is opened here: the device opens (or
/// joins) the AIO's connection when a fan channel is set.
pub fn open(
    dev: nusb::DeviceInfo,
    entry: &'static SupportedLighting,
) -> DeviceResult<Box<dyn Device>> {
    let model = lianli_usb_lcd::model_for(entry.pid)
        .ok_or_else(|| DeviceError::Unsupported(format!("product {:04x}", entry.pid)))?;
    let Kind::H2Lcd { square } = model.kind else {
        return Err(DeviceError::Unsupported(format!(
            "no cooler on {:04x}",
            entry.pid
        )));
    };
    let serial = dev
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let location = crate::transport::usb::location(&dev);
    let info = DeviceInfo {
        id: format!(
            "{DRIVER}:{:04x}:{:04x}:{}",
            entry.vid,
            entry.pid,
            stable_tail(serial.as_deref(), &location)
        ),
        name: entry.name.into(),
        vendor: entry.vendor.into(),
        kind: DeviceKind::Cooler,
        driver: DRIVER.into(),
        location: location.clone(),
        serial,
        firmware: None,
        product: None,
    };
    let key = lianli_usb_link::device_key(entry.vid, entry.pid, &location);
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let link_clock = clock.clone();
    let allow = model.allow();
    let connect = move || {
        let dev = dev.clone();
        lianli_usb_link::connect(&key, entry.name, allow, link_clock.clone(), move || {
            let bulk = NusbBulk::open(dev, 0, true, &[EP_OUT, EP_IN], HOLDERS)?;
            Ok(Box::new(bulk) as Box<dyn BulkIo>)
        })
    };
    let radio: Radio = Box::new(candela_drivers::lianli_wireless::driven_by_radio);
    Ok(Box::new(H2Aio::new(info, square, clock, connect, radio)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::lianli_crypto::{
        CMD_GET_VER, CMD_PUSH_JPG, CMD_QUERY_BLOCK, CMD_STOP_CLOCK, CMD_STOP_PLAY,
        CMD_SYNC_PUMP_FAN, crc16_ccitt, decrypt_header, sync_pump_fan_params,
    };
    use crate::drivers::lianli_usb_link::tests::{framed, jpeg};
    use crate::drivers::lianli_usb_link::{
        CONTROL_MIN_GAP, CONTROL_RELAX_AFTER, FLUSH_READ, STREAM_WINDOW,
    };
    use crate::transport::mock::{Event, MockBus, Reply};
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

    const BY_RADIO: &str = "driven by radio";

    /// Captured from a HydroShift II Square, firmware lianlih2s_0001_0027
    /// (lian-li-linux's test).
    const CAPTURED: [u8; 31] = [
        0xfa, 0xc8, 0x97, 0x02, 0, 0, 0, 0, 0x0b, 0, 0, 0, 0, 0x20, 0, 0, 0, 0, 0, 0, 0x0a, 0x53,
        0xe3, 0x03, 0xe4, 0xe5, 0x66, 0xe1, 0, 0, 0x01,
    ];

    fn reply(prefix: &[u8]) -> Vec<u8> {
        let mut r = vec![0u8; 512];
        r[..prefix.len()].copy_from_slice(prefix);
        r
    }

    /// An AIO that answers each command: frames and QueryBlock with the buffer level
    /// `level` holds, GetH2Params with the captured reply, fans at 1000, 1100 and
    /// 1200 rpm.
    fn aio_at(bus: &MockBus, level: Arc<AtomicU8>) {
        bus.respond(move |e| match e {
            Event::BulkWrite { data, .. } => {
                let cmd = decrypt_header(&data[..512]).unwrap()[0];
                let mut r = reply(&[cmd]);
                match cmd {
                    CMD_GET_VER => r[8..20].copy_from_slice(b"lianlih2_1.7"),
                    CMD_GET_H2_PARAMS => {
                        r = reply(&CAPTURED);
                        r[14..20].copy_from_slice(&[0x03, 0xE8, 0x04, 0x4C, 0x04, 0xB0]);
                    }
                    CMD_PUSH_JPG | CMD_QUERY_BLOCK => r[8] = level.load(Ordering::SeqCst),
                    _ => {}
                }
                vec![Reply::Bulk(r)]
            }
            _ => vec![],
        });
    }

    fn aio(bus: &MockBus) {
        aio_at(bus, Arc::new(AtomicU8::new(0)));
    }

    /// One frame of the screen, as its driver sends it: the JPEG, its reply, the drain.
    fn frame(link: &Link, bus: &MockBus) {
        let picture = jpeg();
        let packet = framed(PacketBuilder::new(bus.clock()).push_jpg(picture.len()), &picture);
        let mut io = link.lock();
        io.write(&packet, Duration::from_secs(2)).unwrap();
        let _ = io.reply(Duration::from_secs(2));
        io.read_flush();
    }

    fn info() -> DeviceInfo {
        DeviceInfo {
            id: "lianli_aio:1cbe:a034:test".into(),
            name: "HydroShift II LCD Square cooler".into(),
            vendor: "Lian Li".into(),
            kind: DeviceKind::Cooler,
            driver: DRIVER.into(),
            location: "mock".into(),
            serial: None,
            firmware: None,
            product: None,
        }
    }

    /// The cooler on a connection of its own, and how often it was opened.
    fn h2(bus: &MockBus, square: bool) -> (H2Aio, Arc<Link>, Arc<AtomicUsize>) {
        let pid = if square { 0xA034 } else { 0xA021 };
        let allow = lianli_usb_lcd::model_for(pid).unwrap().allow();
        let link = Link::private("test", allow, Box::new(bus.bulk()), bus.clock());
        let opens = Arc::new(AtomicUsize::new(0));
        let (l, n) = (link.clone(), opens.clone());
        let dev = H2Aio::new(
            info(),
            square,
            bus.clock(),
            move || {
                n.fetch_add(1, Ordering::SeqCst);
                Ok(l.clone())
            },
            Box::new(|_| None),
        );
        (dev, link, opens)
    }

    /// [`h2`], with Candela's radio driving the cooler with the captured address while
    /// the flag is up.
    fn h2_radio(bus: &MockBus) -> (H2Aio, Arc<Link>, Arc<AtomicBool>) {
        let (mut dev, link, _) = h2(bus, true);
        let driven = Arc::new(AtomicBool::new(false));
        let d = driven.clone();
        dev.radio = Box::new(move |address| {
            (d.load(Ordering::SeqCst) && address[..] == CAPTURED[22..28]).then_some(BY_RADIO)
        });
        (dev, link, driven)
    }

    fn commands(bus: &MockBus) -> Vec<u8> {
        bus.bulk_writes()
            .iter()
            .map(|(_, d)| decrypt_header(&d[..512]).unwrap()[0])
            .collect()
    }

    /// The SyncPumpFan parameters sent, in order.
    fn syncs(bus: &MockBus) -> Vec<(u16, [u8; 3])> {
        bus.bulk_writes()
            .iter()
            .map(|(_, d)| decrypt_header(&d[..512]).unwrap())
            .filter(|p| p[0] == CMD_SYNC_PUMP_FAN)
            .map(|p| {
                let pwm = u16::from_be_bytes([p[12], p[13]]);
                let fans = [p[14], p[15], p[16]];
                assert_eq!(p[8..22], sync_pump_fan_params(pwm, fans), "prefix and CRC");
                (pwm, fans)
            })
            .collect()
    }

    #[test]
    fn readings_come_from_the_captured_reply() {
        let p = parse_params(&reply(&CAPTURED)).unwrap();
        assert_eq!(p.radio, [0xe3, 0x03, 0xe4, 0xe5, 0x66, 0xe1], "bytes 22 to 27");
        assert_eq!(p.coolant, 32);
        assert_eq!(p.pump_rpm, 2643);
        assert_eq!(p.fan_rpm, [0, 0, 0]);
        let mut other = reply(&[CMD_SYNC_PUMP_FAN]);
        other[13] = 105;
        assert_eq!(parse_params(&other), None);
        assert_eq!(parse_params(&reply(&[0x65, 0, 0, 0, 0, 0, 0, 0, 3])), None);
        assert_eq!(parse_params(&reply(&[CMD_GET_H2_PARAMS])[..31]), None);
    }

    #[test]
    fn pump_speed_tables_match_lian_li_linux() {
        let square = [
            (1600, 1590),
            (1800, 1400),
            (2000, 1200),
            (2200, 1000),
            (2400, 800),
            (2600, 600),
            (2800, 358),
            (3000, 90),
            (3200, 0),
        ];
        for (rpm, pwm) in square {
            assert_eq!(rpm_to_pwm(true, rpm), pwm, "Square at {rpm} rpm");
        }
        let circle = [
            (1600, 1500),
            (1720, 1300),
            (1870, 1000),
            (2000, 840),
            (2300, 240),
            (2400, 60),
            (2500, 10),
        ];
        for (rpm, pwm) in circle {
            assert_eq!(rpm_to_pwm(false, rpm), pwm, "Circle at {rpm} rpm");
        }
        // Clamped to the pump's range, and never slower than the floor's PWM, which
        // the allow-list holds it to.
        for square in [false, true] {
            let floor = rpm_to_pwm(square, PUMP_MIN_RPM);
            assert_eq!(rpm_to_pwm(square, 0), floor);
            assert_eq!(duty_to_pwm(square, 0), floor);
            assert_eq!(
                rpm_to_pwm(square, u16::MAX),
                rpm_to_pwm(square, pump_max_rpm(square))
            );
            let mut last = floor;
            for duty in 0..=255 {
                let pwm = duty_to_pwm(square, duty);
                assert!(pwm <= last, "faster with every step");
                last = pwm;
            }
            let kind = Kind::H2Lcd { square };
            assert_eq!(Some(floor), kind.pump_pwm_floor());
        }
    }

    #[test]
    fn percents_map_to_the_pump_and_fan_values() {
        // Square: 1600 of 3200 rpm is 50 %; Circle: 1600 of 2500 is 64 %.
        assert_eq!(pump_duty(true, 50.0), 0);
        assert_eq!(pump_duty(true, 20.0), 0, "never below the floor");
        assert_eq!(pump_duty(true, 75.0), 128);
        assert_eq!(pump_duty(true, 100.0), 255);
        assert_eq!(pump_duty(true, f32::NAN), 255);
        assert_eq!(pump_duty(false, 64.0), 0);
        assert_eq!(pump_duty(false, 100.0), 255);
        assert!((pump_percent(true, 0) - 50.0).abs() < 0.01);
        assert!((pump_percent(false, 0) - 64.0).abs() < 0.01);
        assert!((pump_percent(false, 255) - 100.0).abs() < 0.01);
        assert_eq!(fan_duty(0.0), 26, "at least 10 %");
        assert_eq!(fan_duty(50.0), 128);
        assert_eq!(fan_duty(140.0), 255);
        assert_eq!(fan_duty(f32::NAN), 255);
    }

    #[test]
    fn pacing_follows_lian_li_linux() {
        let z = Duration::ZERO;
        // A rise to full speed goes out at once, on any channel.
        assert!(refresh_due(z, [250; 4], [255, 250, 250, 250]));
        for i in 1..4 {
            let mut after = [250; 4];
            after[i] = 255;
            assert!(refresh_due(z, [250; 4], after));
        }
        // Unchanged values: every 3.6 s.
        assert!(!refresh_due(
            Duration::from_millis(3599),
            [255; 4],
            [255; 4]
        ));
        assert!(refresh_due(Duration::from_millis(3600), [255; 4], [255; 4]));
        // Small changes wait; 8 or more go.
        assert!(!refresh_due(z, [250; 4], [254, 251, 251, 251]));
        assert!(refresh_due(z, [100; 4], [108, 100, 100, 100]));
    }

    #[test]
    fn the_ring_light_is_left_to_the_aio() {
        let bus = MockBus::new();
        aio(&bus);
        let (mut d, _, opens) = h2(&bus, false);
        assert!(d.zones().is_empty());
        assert_eq!(d.total_leds(), 0);
        let caps = d.capabilities();
        assert_eq!(caps.output, OutputMode::EffectsOnly);
        assert!(caps.notes.iter().any(|n| n.contains("ring light shows the AIO's own")));
        assert!(
            caps.notes.iter().any(|n| n.contains("runs at full speed while Candela sets another")),
            "an unmanaged channel's full speed is told"
        );
        assert!(!d.plays_cycles());
        assert_eq!(d.resend(), Resend::NEVER);
        d.start().unwrap();
        d.write_frame(&[]).unwrap();
        d.keepalive().unwrap();
        d.stop().unwrap();
        assert_eq!(opens.load(Ordering::SeqCst), 0);
        assert!(bus.events().is_empty(), "the ring gets nothing");
    }

    #[test]
    fn nothing_is_opened_or_sent_until_a_channel_is_set() {
        let bus = MockBus::new();
        aio(&bus);
        let (mut d, _, opens) = h2(&bus, true);
        d.start().unwrap();
        assert!(
            d.fan_readings()
                .iter()
                .all(|r| r.rpm.is_none() && r.duty.is_none())
        );
        assert!(d.sensor_readings().is_empty());
        d.keepalive().unwrap();
        d.stop().unwrap();
        assert_eq!(opens.load(Ordering::SeqCst), 0);
        assert!(bus.events().is_empty());
        let ids: Vec<String> = d.fan_channels().into_iter().map(|c| c.id).collect();
        assert_eq!(ids, ["pump", "fan1", "fan2", "fan3"]);
        assert_eq!(d.fan_channels()[0].floor, Some(50.0));
        assert!(d.set_fan("fan4", FanSet::Duty(50.0)).is_err());
        let (circle, _, _) = h2(&bus, false);
        assert_eq!(circle.fan_channels()[0].floor, Some(64.0));
        assert_eq!(circle.fan_channels()[1].min_duty, FAN_MIN);
    }

    #[test]
    fn pump_and_fans_go_out_together_and_paced() {
        let bus = MockBus::new();
        aio(&bus);
        let (mut d, _, _) = h2(&bus, true);
        // The pump alone: the wake-up first, the readings for the radio address
        // (third check), then the fans at full speed.
        d.set_fan(PUMP, FanSet::Duty(75.0)).unwrap();
        assert_eq!(
            commands(&bus),
            vec![
                CMD_STOP_PLAY,
                CMD_STOP_CLOCK,
                CMD_GET_VER,
                CMD_GET_H2_PARAMS,
                CMD_SYNC_PUMP_FAN
            ]
        );
        assert_eq!(syncs(&bus), vec![(duty_to_pwm(true, 128), [255; 3])]);
        // A fan set within the second waits; after it, it goes out (no wake-up again).
        bus.clear_events();
        d.set_fan(FANS[0], FanSet::Duty(40.0)).unwrap();
        assert!(bus.bulk_writes().is_empty());
        bus.clock().sleep(MIN_GAP);
        d.set_fan(FANS[0], FanSet::Duty(40.0)).unwrap();
        assert_eq!(syncs(&bus), vec![(duty_to_pwm(true, 128), [102, 255, 255])]);
        // Unchanged: nothing until the 3.6 s refresh.
        bus.clear_events();
        d.set_fan(PUMP, FanSet::Duty(75.0)).unwrap();
        d.set_fan(FANS[0], FanSet::Duty(41.0)).unwrap();
        assert!(bus.bulk_writes().is_empty());
        bus.clock().sleep(REFRESH);
        d.set_fan(PUMP, FanSet::Duty(75.0)).unwrap();
        assert_eq!(syncs(&bus).len(), 1);
        // Full speed never waits (the fan's small change went out with the refresh).
        bus.clear_events();
        d.set_fan(PUMP, FanSet::Duty(100.0)).unwrap();
        assert_eq!(syncs(&bus), vec![(0, [105, 255, 255])]);
        // Every command waits for its reply 250 ms and is written within 200 ms.
        assert!(bus.events().iter().any(|e| matches!(
            e,
            Event::BulkRead { timeout, .. } if *timeout == lianli_usb_link::SYNC_REPLY_WAIT
        )));
        for e in bus.events() {
            if let Event::BulkWrite { timeout, .. } = e {
                assert_eq!(timeout, CONTROL_WRITE);
            }
        }
    }

    #[test]
    fn without_a_stream_the_old_pacing_holds() {
        let bus = MockBus::new();
        let level = Arc::new(AtomicU8::new(4));
        aio_at(&bus, level);
        let (mut d, link, _) = h2(&bus, true);
        link.set_armed();
        // The screen's last frame left the panel at level 4, but 2 s ago: no stream,
        // so the level doesn't matter.
        frame(&link, &bus);
        bus.clock().sleep(STREAM_WINDOW);
        bus.clear_events();
        d.set_fan(PUMP, FanSet::Duty(75.0)).unwrap();
        assert_eq!(syncs(&bus).len(), 1, "at once");
        // One second apart; a rise to full speed at once; unchanged values every 3.6 s.
        bus.clock().sleep(MIN_GAP);
        d.set_fan(PUMP, FanSet::Duty(90.0)).unwrap();
        d.set_fan(PUMP, FanSet::Duty(100.0)).unwrap();
        assert_eq!(syncs(&bus).len(), 3);
        d.set_fan(PUMP, FanSet::Duty(100.0)).unwrap();
        bus.clock().sleep(REFRESH - Duration::from_millis(10));
        d.set_fan(PUMP, FanSet::Duty(100.0)).unwrap();
        assert_eq!(syncs(&bus).len(), 3);
        bus.clock().sleep(Duration::from_millis(10));
        d.set_fan(PUMP, FanSet::Duty(100.0)).unwrap();
        assert_eq!(syncs(&bus).len(), 4);
    }

    #[test]
    fn while_the_screen_streams_a_command_waits_for_a_low_buffer() {
        let bus = MockBus::new();
        let level = Arc::new(AtomicU8::new(4));
        aio_at(&bus, level.clone());
        let (mut d, link, _) = h2(&bus, true);
        // No stream yet: at once, after the wake-up.
        d.set_fan(PUMP, FanSet::Duty(75.0)).unwrap();
        assert_eq!(syncs(&bus).len(), 1);
        bus.clock().sleep(CONTROL_MIN_GAP);
        bus.clear_events();
        // The screen streams and the panel reports 4, then 3: the new speed waits, a
        // rise to full speed too.
        for (l, duty) in [(4, 90.0), (4, 100.0), (3, 90.0)] {
            level.store(l, Ordering::SeqCst);
            frame(&link, &bus);
            d.set_fan(PUMP, FanSet::Duty(duty)).unwrap();
            bus.clock().sleep(Duration::from_millis(900));
        }
        assert!(syncs(&bus).is_empty());
        assert_eq!(
            d.fan_readings()[0].duty.map(f32::round),
            Some(75.0),
            "the AIO still has 75 %"
        );
        // At 1 the latest values go out, right after the frame that reported it.
        level.store(1, Ordering::SeqCst);
        frame(&link, &bus);
        d.set_fan(PUMP, FanSet::Duty(95.0)).unwrap();
        let pwm = duty_to_pwm(true, pump_duty(true, 95.0));
        assert_eq!(syncs(&bus), vec![(pwm, [255; 3])]);
        let cmds = commands(&bus);
        assert_eq!(&cmds[cmds.len() - 2..], &[CMD_PUSH_JPG, CMD_SYNC_PUMP_FAN]);
        assert_eq!(d.fan_readings()[0].duty.map(f32::round), Some(95.0));
    }

    #[test]
    fn a_command_held_3_s_goes_out_at_level_3_but_never_at_4() {
        let bus = MockBus::new();
        let level = Arc::new(AtomicU8::new(4));
        aio_at(&bus, level.clone());
        let (mut d, link, _) = h2(&bus, false);
        // The screen's start-up armed the AIO, and the screen streams.
        link.set_armed();
        // At 4 the first command waits however long.
        for _ in 0..8 {
            frame(&link, &bus);
            d.set_fan(FANS[0], FanSet::Duty(50.0)).unwrap();
            bus.clock().sleep(Duration::from_secs(1));
        }
        assert!(syncs(&bus).is_empty());
        // At 3 it goes out: it has waited more than 3 s.
        level.store(3, Ordering::SeqCst);
        frame(&link, &bus);
        d.set_fan(FANS[0], FanSet::Duty(50.0)).unwrap();
        assert_eq!(syncs(&bus), vec![(duty_to_pwm(false, 255), [128, 255, 255])]);
        // The next one, at 3 from the start: held 2.8 s, out at 3 s.
        bus.clock().sleep(CONTROL_MIN_GAP);
        bus.clear_events();
        frame(&link, &bus);
        d.set_fan(FANS[0], FanSet::Duty(70.0)).unwrap();
        let held_at = bus.elapsed();
        for _ in 0..2 {
            bus.clock().sleep(Duration::from_millis(1_400));
            frame(&link, &bus);
            d.set_fan(FANS[0], FanSet::Duty(70.0)).unwrap();
        }
        assert!(syncs(&bus).is_empty(), "held {:?}", bus.elapsed() - held_at);
        bus.clock()
            .sleep(CONTROL_RELAX_AFTER - (bus.elapsed() - held_at));
        d.set_fan(FANS[0], FanSet::Duty(70.0)).unwrap();
        assert_eq!(syncs(&bus), vec![(duty_to_pwm(false, 255), [179, 255, 255])]);
    }

    #[test]
    fn a_command_held_for_long_is_a_fan_error() {
        let bus = MockBus::new();
        let level = Arc::new(AtomicU8::new(4));
        aio_at(&bus, level.clone());
        let (mut d, link, _) = h2(&bus, true);
        link.set_armed();
        let t0 = bus.elapsed();
        for _ in 0..20 {
            frame(&link, &bus);
            let held = bus.elapsed() - t0;
            let r = d.set_fan(PUMP, FanSet::Duty(80.0));
            assert_eq!(r.is_err(), held > HELD_TOO_LONG, "{held:?}: {r:?}");
            bus.clock().sleep(Duration::from_secs(1));
        }
        // It still goes out as soon as there is room.
        level.store(1, Ordering::SeqCst);
        frame(&link, &bus);
        d.set_fan(PUMP, FanSet::Duty(80.0)).unwrap();
        assert_eq!(syncs(&bus).len(), 1);
    }

    #[test]
    fn a_wake_up_that_failed_is_sent_again() {
        let wakes = |bus: &MockBus| commands(bus).iter().filter(|c| **c == CMD_STOP_PLAY).count();
        // Refused by the handle, then unanswered.
        for refused in [true, false] {
            let bus = MockBus::new();
            if refused {
                aio(&bus);
                bus.fail_bulk_writes(1, crate::transport::mock::Fail::Stall);
            }
            let (mut d, link, _) = h2(&bus, true);
            d.set_fan(PUMP, FanSet::Duty(75.0)).unwrap();
            assert!(!link.armed());
            assert_eq!(syncs(&bus).len(), 1, "the speed goes out all the same");
            // Not at every call, but again after 30 s.
            aio(&bus);
            bus.clear_events();
            bus.clock().sleep(WAKE_RETRY - Duration::from_secs(1));
            d.set_fan(PUMP, FanSet::Duty(75.0)).unwrap();
            assert_eq!(wakes(&bus), 0);
            bus.clock().sleep(Duration::from_secs(1));
            d.set_fan(PUMP, FanSet::Duty(75.0)).unwrap();
            assert_eq!(wakes(&bus), 1);
            assert!(link.armed());
        }
    }

    #[test]
    fn while_the_screen_streams_commands_are_3_6_s_apart() {
        let bus = MockBus::new();
        aio(&bus);
        let (mut d, link, _) = h2(&bus, true);
        link.set_armed();
        let mut sent_at = Vec::new();
        for step in 0..200 {
            frame(&link, &bus);
            bus.clear_events();
            // A new speed every 100 ms, a rise to full speed every other time.
            let duty = if step % 2 == 0 { 100.0 } else { 60.0 };
            d.set_fan(PUMP, FanSet::Duty(duty)).unwrap();
            if !syncs(&bus).is_empty() {
                sent_at.push(bus.elapsed());
            }
            bus.clock().sleep(Duration::from_millis(100));
        }
        assert!(sent_at.len() >= 5, "{sent_at:?}");
        for pair in sent_at.windows(2) {
            assert!(pair[1] - pair[0] >= CONTROL_MIN_GAP, "{sent_at:?}");
        }
    }

    #[test]
    fn while_the_screen_streams_readings_are_asked_every_2_31_s() {
        let bus = MockBus::new();
        aio_at(&bus, Arc::new(AtomicU8::new(4)));
        let (mut d, link, _) = h2(&bus, true);
        link.set_armed();
        d.set_fan(FANS[0], FanSet::Duty(50.0)).unwrap();
        let mut asked_at = Vec::new();
        for _ in 0..100 {
            frame(&link, &bus);
            bus.clear_events();
            let fans = d.fan_readings();
            let sensors = d.sensor_readings();
            // At level 4 too, one write each time; the last readings in between.
            match commands(&bus).as_slice() {
                [] => {}
                [CMD_GET_H2_PARAMS] => asked_at.push(bus.elapsed()),
                other => panic!("{other:?}"),
            }
            assert_eq!(fans[1].rpm, Some(1000));
            assert_eq!(sensors.len(), 1);
            bus.clock().sleep(Duration::from_millis(100));
        }
        assert!(asked_at.len() >= 4, "{asked_at:?}");
        for pair in asked_at.windows(2) {
            assert!(pair[1] - pair[0] >= STREAM_PARAMS_INTERVAL, "{asked_at:?}");
        }
        // Without a stream one exchange serves for 300 ms again.
        bus.clock().sleep(STREAM_WINDOW);
        bus.clear_events();
        d.fan_readings();
        bus.clock().sleep(PARAMS_TTL);
        d.fan_readings();
        assert_eq!(commands(&bus), vec![CMD_GET_H2_PARAMS, CMD_GET_H2_PARAMS]);
    }

    #[test]
    fn the_pump_never_goes_below_its_floor() {
        let bus = MockBus::new();
        aio(&bus);
        let (mut d, _, _) = h2(&bus, false);
        d.set_fan(PUMP, FanSet::Duty(0.0)).unwrap();
        assert_eq!(syncs(&bus), vec![(1500, [255; 3])]);
        assert_eq!(d.fan_readings()[0].duty.map(f32::round), Some(64.0));
    }

    /// Was `handing_every_channel_back_stops_the_commands`: the third check found no
    /// source for the AIO taking its own control back, so nothing is handed back. The
    /// last release sends one last command with the exit speeds, and its reply is
    /// awaited; after it nothing more goes out.
    #[test]
    fn letting_go_of_the_last_channel_sends_the_exit_speeds() {
        let bus = MockBus::new();
        aio(&bus);
        let (mut d, link, _) = h2(&bus, true);
        assert!(d.fan_channels().iter().all(|c| !c.can_hand_back), "no hand-back");
        assert!(matches!(d.set_fan(FANS[1], FanSet::Hardware), Err(DeviceError::Unsupported(_))));
        d.set_fan(PUMP, FanSet::Duty(60.0)).unwrap();
        d.set_fan(FANS[1], FanSet::Duty(30.0)).unwrap();
        d.fan_readings();
        bus.clock().sleep(REFRESH);
        // The service lets go of the pump (exit speed 80 %) while fan 2 stays: the
        // pump keeps 80 %.
        bus.clear_events();
        d.set_fan(PUMP, FanSet::Duty(80.0)).unwrap();
        d.set_fan(PUMP, FanSet::Release).unwrap();
        d.fan_readings();
        let pump80 = duty_to_pwm(true, pump_duty(true, 80.0));
        assert_eq!(syncs(&bus), vec![(pump80, [255, 77, 255])]);
        bus.clock().sleep(REFRESH);
        // Then of fan 2 (exit 40 %), and of the two fans it never set: the last
        // command carries the exit speeds, and is answered.
        bus.clear_events();
        d.set_fan(FANS[1], FanSet::Duty(40.0)).unwrap();
        for id in [FANS[0], FANS[1], FANS[2]] {
            d.set_fan(id, FanSet::Release).unwrap();
        }
        assert_eq!(syncs(&bus).last(), Some(&(pump80, [255, 102, 255])));
        assert!(!d.owed);
        assert!(bus.events().iter().any(|e| matches!(
            e,
            Event::BulkRead { timeout, .. } if *timeout == lianli_usb_link::SYNC_REPLY_WAIT
        )));
        // Nothing more after it, the stop included.
        bus.clear_events();
        for _ in 0..5 {
            bus.clock().sleep(REFRESH);
            frame(&link, &bus);
            assert!(!link.lock().flush_cooling().unwrap());
            d.keepalive().unwrap();
            assert!(d.fan_readings().iter().all(|r| r.duty.is_none()));
            d.sensor_readings();
        }
        d.stop().unwrap();
        assert!(syncs(&bus).is_empty());
        assert!(
            commands(&bus).iter().all(|c| *c == CMD_PUSH_JPG),
            "nothing but the screen's frames"
        );
    }

    /// A channel released without an exit speed right before (the service's "keep"),
    /// or still managed at the stop, gets full speed in the last command: never a
    /// curve's value.
    #[test]
    fn without_an_exit_speed_the_last_command_has_full_speed() {
        let bus = MockBus::new();
        aio(&bus);
        let (mut d, _, _) = h2(&bus, false);
        d.set_fan(PUMP, FanSet::Duty(70.0)).unwrap();
        d.set_fan(FANS[0], FanSet::Duty(20.0)).unwrap();
        d.fan_readings();
        bus.clock().sleep(REFRESH);
        bus.clear_events();
        d.set_fan(FANS[0], FanSet::Release).unwrap();
        assert_eq!(syncs(&bus), vec![(duty_to_pwm(false, pump_duty(false, 70.0)), [255; 3])]);
        d.set_fan(PUMP, FanSet::Release).unwrap();
        assert_eq!(syncs(&bus)[1], (duty_to_pwm(false, FULL), [255; 3]));
        // Candela stops with a channel still set: the stop sends the last command.
        bus.clock().sleep(REFRESH);
        d.set_fan(FANS[2], FanSet::Duty(15.0)).unwrap();
        bus.clear_events();
        d.stop().unwrap();
        assert_eq!(syncs(&bus), vec![(duty_to_pwm(false, FULL), [255; 3])]);
        // Within a second of the one before, it waits for the second to pass.
        let (mut d, _, _) = h2(&bus, false);
        d.set_fan(PUMP, FanSet::Duty(70.0)).unwrap();
        let before = bus.elapsed();
        d.set_fan(PUMP, FanSet::Release).unwrap();
        assert!(bus.elapsed() - before >= MIN_GAP);
    }

    /// The last command isn't done until the AIO answers it: the release says so (the
    /// service tries again), and the stop sends it once more.
    #[test]
    fn the_last_command_waits_for_its_reply() {
        let bus = MockBus::new();
        aio(&bus);
        let (mut d, _, _) = h2(&bus, true);
        d.set_fan(PUMP, FanSet::Duty(60.0)).unwrap();
        bus.clock().sleep(REFRESH);
        // The AIO stops answering the pump and fan command.
        bus.respond(move |e| match e {
            Event::BulkWrite { data, .. } if decrypt_header(&data[..512]).unwrap()[0] == CMD_SYNC_PUMP_FAN => vec![],
            Event::BulkWrite { data, .. } => vec![Reply::Bulk(reply(&[decrypt_header(&data[..512]).unwrap()[0]]))],
            _ => vec![],
        });
        bus.clear_events();
        d.set_fan(PUMP, FanSet::Duty(100.0)).unwrap();
        let r = d.set_fan(PUMP, FanSet::Release);
        assert!(matches!(r, Err(DeviceError::Protocol(_))), "{r:?}");
        assert!(d.owed);
        assert!(d.stop().is_err());
        // It answers again: the stop sends it, and that is the end.
        aio(&bus);
        bus.clear_events();
        d.stop().unwrap();
        assert_eq!(syncs(&bus), vec![(0, [255; 3])]);
        bus.clear_events();
        d.stop().unwrap();
        assert!(bus.events().is_empty());
    }

    /// While the screen streams, the last command keeps to the buffer rule like any
    /// other: never onto a full buffer.
    #[test]
    fn while_the_screen_streams_the_last_command_waits_for_room() {
        let bus = MockBus::new();
        let level = Arc::new(AtomicU8::new(1));
        aio_at(&bus, level.clone());
        let (mut d, link, _) = h2(&bus, true);
        link.set_armed();
        d.set_fan(PUMP, FanSet::Duty(60.0)).unwrap();
        bus.clock().sleep(CONTROL_MIN_GAP);
        // At level 1 it goes out at once, held and sent from the release (full speed:
        // the readings came in between, so no exit speed).
        d.fan_readings();
        frame(&link, &bus);
        bus.clear_events();
        d.set_fan(PUMP, FanSet::Release).unwrap();
        assert_eq!(syncs(&bus), vec![(0, [255; 3])]);
        // At level 4 it waits: here until the stream ends (no frame for 2 s).
        d.set_fan(PUMP, FanSet::Duty(60.0)).unwrap();
        bus.clock().sleep(CONTROL_MIN_GAP);
        level.store(4, Ordering::SeqCst);
        d.fan_readings();
        frame(&link, &bus);
        let last_frame = bus.elapsed();
        bus.clear_events();
        d.set_fan(PUMP, FanSet::Release).unwrap();
        assert_eq!(syncs(&bus), vec![(0, [255; 3])]);
        assert!(bus.elapsed() - last_frame >= STREAM_WINDOW, "not onto a full buffer");
        assert_eq!(commands(&bus).last(), Some(&CMD_SYNC_PUMP_FAN));
    }

    /// Third check: while Candela's radio drives the cooler (by the radio address in
    /// the readings), nothing more goes out by cable and the cable shows no channels.
    #[test]
    fn while_the_radio_drives_the_cooler_the_cable_is_silent() {
        let bus = MockBus::new();
        aio(&bus);
        let (mut d, link, driven) = h2_radio(&bus);
        driven.store(true, Ordering::SeqCst);
        // Before the first readings the address isn't known: the wake-up and the
        // readings go out, no speed.
        assert_eq!(d.fan_channels().len(), 4);
        let r = d.set_fan(PUMP, FanSet::Duty(60.0));
        assert!(matches!(&r, Err(DeviceError::Unsupported(m)) if m == BY_RADIO), "{r:?}");
        assert_eq!(
            commands(&bus),
            vec![CMD_STOP_PLAY, CMD_STOP_CLOCK, CMD_GET_VER, CMD_GET_H2_PARAMS]
        );
        assert!(d.fan_channels().is_empty(), "no second set of channels");
        assert_eq!(d.warning().as_deref(), Some(BY_RADIO));
        // From then on: nothing at all, readings, releases and the stop included.
        bus.clear_events();
        for _ in 0..3 {
            bus.clock().sleep(REFRESH);
            frame(&link, &bus);
            assert!(d.set_fan(FANS[0], FanSet::Duty(50.0)).is_err());
            assert!(d.fan_readings().is_empty());
            assert!(d.sensor_readings().is_empty());
            assert!(!link.lock().flush_cooling().unwrap(), "nothing held");
        }
        assert!(matches!(d.set_fan(FANS[0], FanSet::Release), Err(DeviceError::Unsupported(_))));
        assert!(matches!(d.set_fan(PUMP, FanSet::Release), Ok(()) | Err(DeviceError::Unsupported(_))));
        d.stop().unwrap();
        assert!(commands(&bus).iter().all(|c| *c == CMD_PUSH_JPG), "{:?}", commands(&bus));
        // The radio lets go of it: the cable drives it again.
        driven.store(false, Ordering::SeqCst);
        bus.clock().sleep(STREAM_WINDOW);
        bus.clear_events();
        assert_eq!(d.fan_channels().len(), 4);
        assert!(d.warning().is_none());
        d.set_fan(PUMP, FanSet::Duty(60.0)).unwrap();
        assert_eq!(syncs(&bus).len(), 1);
    }

    /// An address of zeros: bound to no controller, the cable drives it.
    #[test]
    fn a_cooler_without_a_radio_address_is_the_cables() {
        let bus = MockBus::new();
        aio(&bus);
        let (mut d, _, _) = h2(&bus, true);
        d.radio = Box::new(|_| Some(BY_RADIO));
        bus.respond(move |e| match e {
            Event::BulkWrite { data, .. } => {
                let cmd = decrypt_header(&data[..512]).unwrap()[0];
                let mut r = reply(&[cmd]);
                if cmd == CMD_GET_H2_PARAMS {
                    r = reply(&CAPTURED);
                    r[22..28].fill(0);
                }
                vec![Reply::Bulk(r)]
            }
            _ => vec![],
        });
        d.set_fan(PUMP, FanSet::Duty(60.0)).unwrap();
        assert_eq!(syncs(&bus).len(), 1);
        assert_eq!(d.fan_channels().len(), 4);
    }

    #[test]
    fn a_cooler_that_goes_leaves_nothing_held() {
        let bus = MockBus::new();
        aio_at(&bus, Arc::new(AtomicU8::new(4)));
        let (mut d, link, _) = h2(&bus, true);
        link.set_armed();
        frame(&link, &bus);
        d.set_fan(PUMP, FanSet::Duty(80.0)).unwrap();
        drop(d);
        bus.clock().sleep(STREAM_WINDOW);
        assert!(!link.lock().flush_cooling().unwrap());
        assert!(syncs(&bus).is_empty());
    }

    #[test]
    fn one_exchange_serves_both_readings() {
        let bus = MockBus::new();
        aio(&bus);
        let (mut d, _, _) = h2(&bus, true);
        d.set_fan(FANS[2], FanSet::Duty(50.0)).unwrap();
        // (The first set read them already, for the radio address.)
        bus.clock().sleep(PARAMS_TTL);
        bus.clear_events();
        let fans = d.fan_readings();
        let sensors = d.sensor_readings();
        assert_eq!(commands(&bus), vec![CMD_GET_H2_PARAMS]);
        let rpm: Vec<Option<u32>> = fans.iter().map(|r| r.rpm).collect();
        assert_eq!(rpm, vec![Some(2643), Some(1000), Some(1100), Some(1200)]);
        assert_eq!(fans[3].duty.map(f32::round), Some(50.0));
        assert_eq!(
            fans[1].duty,
            Some(100.0),
            "an unmanaged fan runs at full speed"
        );
        assert_eq!(sensors.len(), 1);
        assert_eq!(sensors[0].id, "lianli_aio:1cbe:a034:test/coolant");
        assert_eq!(sensors[0].value, 32.0);
        // A reply meant for another command gets a second try.
        bus.clock().sleep(PARAMS_TTL);
        bus.clear_events();
        bus.push_bulk(reply(&[CMD_SYNC_PUMP_FAN]));
        let fans = d.fan_readings();
        assert_eq!(commands(&bus), vec![CMD_GET_H2_PARAMS, CMD_GET_H2_PARAMS]);
        assert_eq!(fans[0].rpm, Some(2643));
    }

    #[test]
    fn while_the_screen_streams_a_late_reply_gets_a_second_read_not_a_second_write() {
        let bus = MockBus::new();
        aio(&bus);
        let (mut d, link, _) = h2(&bus, true);
        link.set_armed();
        d.set_fan(FANS[2], FanSet::Duty(50.0)).unwrap();
        // (The first set read them already, for the radio address.)
        bus.clock().sleep(STREAM_PARAMS_INTERVAL);
        frame(&link, &bus);
        bus.clear_events();
        bus.push_bulk(reply(&[CMD_SYNC_PUMP_FAN]));
        let fans = d.fan_readings();
        assert_eq!(commands(&bus), vec![CMD_GET_H2_PARAMS]);
        assert_eq!(fans[0].rpm, Some(2643));
        assert!(bus.events().iter().any(|e| matches!(
            e,
            Event::BulkRead { timeout, .. } if *timeout == STREAM_SECOND_READ
        )));
    }

    #[test]
    fn a_device_that_went_away_ends_the_cooler() {
        let bus = MockBus::new();
        aio(&bus);
        let (mut d, link, _) = h2(&bus, true);
        d.set_fan(PUMP, FanSet::Duty(80.0)).unwrap();
        link.mark_gone();
        bus.clock().sleep(REFRESH);
        let r = d.set_fan(PUMP, FanSet::Duty(80.0));
        assert!(matches!(r, Err(DeviceError::Disconnected)), "{r:?}");
    }

    /// A header's plaintext as Candela sends it, its timestamp (bytes 4 to 7) at 0.
    fn plain(cmd: u8, params: &[u8]) -> Vec<u8> {
        let mut p = vec![0u8; 500];
        p[0] = cmd;
        p[2..4].copy_from_slice(&[0x1A, 0x6D]);
        p[8..8 + params.len()].copy_from_slice(params);
        p
    }

    /// Every write, each a bare 512-byte header whose timestamp rises, as its plaintext
    /// with the timestamp at 0: equal plaintexts are equal bytes.
    fn written(bus: &MockBus) -> Vec<Vec<u8>> {
        let mut last = None;
        bus.bulk_writes()
            .iter()
            .map(|(endpoint, data)| {
                assert_eq!((*endpoint, data.len()), (EP_OUT, 512), "a header alone");
                assert!(data[504..510].iter().all(|&b| b == 0));
                let mut p = decrypt_header(data).unwrap();
                let at = u32::from_le_bytes([p[4], p[5], p[6], p[7]]);
                assert!(last.is_none_or(|l| at > l), "timestamps rise");
                last = Some(at);
                p[4..8].fill(0);
                p
            })
            .collect()
    }

    /// SyncPumpFan with the pump at its top speed (the speed tables' 0 on the Square,
    /// 3200 rpm; 10 on the Circle, 2500 rpm) and the three fans at 255.
    fn full_speed(square: bool) -> Vec<u8> {
        let pwm = if square { 0x00 } else { 0x0A };
        let mut params = vec![0xFF, 0x0F, 0xA2, 0x00, 0x00, pwm, 0xFF, 0xFF, 0xFF, 0, 0, 0];
        params.extend(crc16_ccitt(&params).to_be_bytes());
        plain(CMD_SYNC_PUMP_FAN, &params)
    }

    fn full(channels: &[&str]) -> Vec<(String, FanSet)> {
        channels.iter().map(|c| (c.to_string(), FanSet::Duty(100.0))).collect()
    }

    /// The emergency service's pause between two tries.
    const PAUSE: Duration = Duration::from_secs(2);

    /// What the emergency service does with an AIO it opened afresh (never started):
    /// full speed for the channels it recorded. The wake-up with each reply read and
    /// 150 ms after each, the readings, then the last command with the pump at its top
    /// speed and the fans at 255, and its reply; nothing else, nothing after it. With
    /// the pump alone asked the fans get full speed with it: the same bytes. No channel
    /// can be handed back.
    #[test]
    fn the_emergency_service_rescues_pump_and_fans_with_one_set() {
        let all = [PUMP, FANS[0], FANS[1], FANS[2]];
        for square in [false, true] {
            for asked in [&all[..], &all[..1]] {
                let bus = MockBus::new();
                aio(&bus);
                let (mut d, link, opens) = h2(&bus, square);
                assert!(
                    d.fan_channels()
                        .iter()
                        .all(|c| c.rescued_by == candela_core::RescueBy::OneSet)
                );
                let done = d.rescue_fans(&full(asked));
                assert_eq!(done.len(), asked.len());
                assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
                let expected = vec![
                    plain(CMD_STOP_PLAY, &[]),
                    plain(CMD_STOP_CLOCK, &[]),
                    plain(CMD_GET_VER, &[]),
                    plain(CMD_GET_H2_PARAMS, &[]),
                    full_speed(square),
                ];
                assert_eq!(written(&bus), expected, "square: {square}");
                let reads: Vec<Duration> = bus
                    .events()
                    .iter()
                    .filter_map(|e| match e {
                        Event::BulkRead { timeout, .. } => Some(*timeout),
                        _ => None,
                    })
                    .collect();
                let wait = lianli_usb_link::SYNC_REPLY_WAIT;
                assert_eq!(reads, [REPLY_WAIT, REPLY_WAIT, REPLY_WAIT, REPLY_WAIT, FLUSH_READ, wait, FLUSH_READ]);
                assert_eq!(bus.sleeps(), [WAKE_STEP; 3]);
                assert!(bus.elapsed() < Duration::from_secs(1), "{:?}", bus.elapsed());
                assert!(link.armed() && !d.owed);
                assert_eq!(opens.load(Ordering::SeqCst), 1);
                bus.clear_events();
                drop(d);
                assert!(bus.events().is_empty(), "nothing after it");
            }
        }
        // A hand-back or a channel it doesn't have: refused, nothing opened or sent.
        let bus = MockBus::new();
        aio(&bus);
        let (mut d, _, opens) = h2(&bus, true);
        let done = d.rescue_fans(&[
            (PUMP.to_string(), FanSet::Hardware),
            ("fan4".to_string(), FanSet::Duty(100.0)),
        ]);
        assert!(done.iter().all(|(_, r)| matches!(r, Err(DeviceError::Unsupported(_)))), "{done:?}");
        assert_eq!(opens.load(Ordering::SeqCst), 0);
        assert!(bus.events().is_empty());
        // Exit speeds from before don't count: all four at full speed.
        d.exits = [Some(26); 4];
        assert!(d.rescue_fans(&full(&[FANS[2]]))[0].1.is_ok());
        assert_eq!(written(&bus).last(), Some(&full_speed(true)));
    }

    /// An AIO that doesn't answer yet: each try says so for every channel and ends
    /// within 10 s, and the next one, 2 s later as the emergency service asks, goes on
    /// from what worked: the wake-up again (not only after 30 s), the readings, the
    /// command.
    #[test]
    fn a_rescue_goes_on_from_where_the_aio_stopped_answering() {
        let bus = MockBus::new();
        let (mut d, link, _) = h2(&bus, true);
        let sets = full(&[PUMP, FANS[1]]);
        let rescue = |d: &mut H2Aio, says: &str| {
            let began = bus.elapsed();
            let done = d.rescue_fans(&sets);
            assert!(bus.elapsed() - began <= Duration::from_secs(10), "{:?}", bus.elapsed() - began);
            for (_, r) in &done {
                match r {
                    Err(e) if !says.is_empty() => assert!(e.to_string().contains(says), "{e}"),
                    r => assert!(says.is_empty() && r.is_ok(), "{r:?}"),
                }
            }
            let cmds = commands(&bus);
            bus.clock().sleep(PAUSE);
            bus.clear_events();
            cmds
        };
        // Silent: the wake-up alone.
        assert_eq!(
            rescue(&mut d, "wake-up"),
            [CMD_STOP_PLAY, CMD_STOP_CLOCK, CMD_GET_VER]
        );
        assert!(!link.armed());
        // It answers all but the readings: the wake-up again, the readings twice.
        let but = |missing: u8| {
            move |e: &Event| match e {
                Event::BulkWrite { data, .. } => {
                    let cmd = decrypt_header(&data[..512]).unwrap()[0];
                    match cmd {
                        _ if cmd == missing => vec![],
                        CMD_GET_H2_PARAMS => vec![Reply::Bulk(reply(&CAPTURED))],
                        _ => vec![Reply::Bulk(reply(&[cmd]))],
                    }
                }
                _ => vec![],
            }
        };
        bus.respond(but(CMD_GET_H2_PARAMS));
        assert_eq!(
            rescue(&mut d, "timed out"),
            [CMD_STOP_PLAY, CMD_STOP_CLOCK, CMD_GET_VER, CMD_GET_H2_PARAMS, CMD_GET_H2_PARAMS]
        );
        assert!(link.armed());
        // All but the command: the command alone, unanswered.
        bus.respond(but(CMD_SYNC_PUMP_FAN));
        assert_eq!(rescue(&mut d, "didn't answer"), [CMD_GET_H2_PARAMS, CMD_SYNC_PUMP_FAN]);
        // (The readings were answered this time, so they aren't asked again.)
        assert_eq!(rescue(&mut d, "didn't answer"), [CMD_SYNC_PUMP_FAN]);
        // It answers: the command once more, and done.
        aio(&bus);
        let before = bus.elapsed();
        assert_eq!(rescue(&mut d, ""), [CMD_SYNC_PUMP_FAN]);
        assert!(bus.elapsed() - before < Duration::from_secs(3));
    }

    /// A wake-up answered slowly ends the try, so none takes much more than 10 s: the
    /// readings and the command follow at the next. A cooler that went away says so.
    #[test]
    fn a_slow_wake_up_ends_the_try_and_a_cooler_that_went_away_says_so() {
        let bus = MockBus::new();
        let clock = bus.clock();
        bus.respond(move |e| match e {
            Event::BulkWrite { data, .. } => {
                let cmd = decrypt_header(&data[..512]).unwrap()[0];
                if matches!(cmd, CMD_STOP_PLAY | CMD_STOP_CLOCK | CMD_GET_VER) {
                    clock.sleep(Duration::from_millis(1_900));
                }
                let r = if cmd == CMD_GET_H2_PARAMS { reply(&CAPTURED) } else { reply(&[cmd]) };
                vec![Reply::Bulk(r)]
            }
            _ => vec![],
        });
        let (mut d, link, _) = h2(&bus, false);
        let sets = full(&[PUMP]);
        let done = d.rescue_fans(&sets);
        assert!(done[0].1.as_ref().is_err_and(|e| e.to_string().contains("slow")), "{done:?}");
        assert_eq!(commands(&bus), [CMD_STOP_PLAY, CMD_STOP_CLOCK, CMD_GET_VER]);
        assert!(link.armed());
        bus.clock().sleep(PAUSE);
        bus.clear_events();
        let done = d.rescue_fans(&sets);
        assert!(done[0].1.is_ok(), "{done:?}");
        assert_eq!(written(&bus), [plain(CMD_GET_H2_PARAMS, &[]), full_speed(false)]);
        // Gone: every channel says so, and nothing goes out.
        link.mark_gone();
        bus.clear_events();
        let done = d.rescue_fans(&full(&[PUMP, FANS[0], FANS[1], FANS[2]]));
        assert!(done.iter().all(|(_, r)| matches!(r, Err(DeviceError::Disconnected))), "{done:?}");
        assert!(bus.events().is_empty());
    }

    #[test]
    fn the_table_lists_both_models() {
        for e in SUPPORTED {
            assert!(e.usb_bulk && e.experimental && e.vid == 0x1CBE && e.driver == DRIVER);
            let model = lianli_usb_lcd::model_for(e.pid).unwrap();
            assert!(matches!(model.kind, Kind::H2Lcd { .. }), "{}", e.name);
        }
        assert_eq!(SUPPORTED.len(), 2);
    }
}

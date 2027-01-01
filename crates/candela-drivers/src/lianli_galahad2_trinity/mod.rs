//! Lian Li Galahad II Trinity AIO (`0416:7371` Performance, `0416:7373` the regular
//! one): pump and fan speed, and the pump head's and fans' lighting. It has no screen
//! and no coolant sensor.
//!
//! **Experimental**, untested on real hardware. Ported from lian-li-linux
//! (<https://github.com/sgtaziz/lian-li-linux>, commit 09b7ffecc8):
//! `crates/lianli-devices/src/galahad2_trinity.rs`, with the pump floor from
//! `crates/lianli-shared/src/aio.rs` and the lighting defaults from
//! `crates/lianli-shared/src/rgb.rs`. Its licence:
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2026 sgtaziz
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
//! What the AIO does on hardware comes from FanControl.LianLi (MIT, see
//! `THIRD-PARTY-NOTICES.md` and `docs/research/lianli.md`): it keeps commanded duties
//! across a full power cut, has no thermal failsafe of its own, and ignores the
//! motherboard-sync byte of the fan command; L-Connect's lowest fan duty is 10 %.
//!
//! # The hardware
//!
//! The AIO is opened on its vendor interface (usage page `0xFF1B`, as lian-li-linux
//! does). Every message is a 64-byte output report `01 cmd 00 00 00 len data…` (see
//! [`protocol`]); the handshake (`81`) and firmware request (`86`) are answered with a
//! report echoing the command byte, the other commands aren't answered. Candela asks
//! for the firmware version when it opens the AIO.
//!
//! No speed goes out before one of those two has been answered since the AIO was
//! opened (third check, `docs/research/lianli.md` T.7): until then the channels say
//! they wait for the cooler, and each try asks the handshake again (after a failed
//! one, less often).
//!
//! # Safety
//!
//! Because the AIO keeps what it is told even without power and won't speed up by
//! itself:
//! - the pump never gets less than 30 % (lian-li-linux's floor for both variants),
//!   the fans never less than 10 %;
//! - a speed goes out only when it changes, and small changes are thinned out
//!   ([`crate::lianli_kept`]); nothing is refreshed;
//! - nothing is sent for a channel until the service sets it, and when Candela stops
//!   the service sends each channel's exit setting: by default the pump runs at
//!   100 %; it can also go back to the motherboard's pump header (`8A [01 64]`). The
//!   fans can't be handed back (the AIO ignores the sync byte), so they get a speed
//!   of their own, 100 % by default, which they keep until something else sets them.
//!
//! While Candela sets a channel, the speeds are read from the handshake about once a
//! second; after a failed read, less often.
//!
//! # Lighting
//!
//! lian-li-linux shows direct colours on this AIO as a static colour per zone (`83`
//! for the pump head, `85` for the fans). Candela sends the pump head's two rings
//! (8 LEDs inside, 12 outside) one colour each, with the inner and outer scopes a
//! static effect may take, and the fans one colour. Nobody knows whether the AIO
//! writes each light command to its flash memory, so, as on Candela's Galahad II LCD,
//! nothing is sent until the user chooses "Candela colours" in the device's options;
//! then it only gets lighting that stands still ([`OutputMode::Still`]): a zone's
//! colour (the mean of its LEDs) goes out only when it visibly changes, at most once
//! a second, and a moving effect is one colour that fits. When Candela stops, the lights keep the last
//! colours (lian-li-linux hands nothing back either).
//!
//! # What is never sent
//!
//! The AIO's own effects, brightness levels, effect speeds and directions, the "all
//! rings" scope, motherboard ARGB sync and fan sync to the pump on the light
//! commands, another fan LED count, motherboard sync for the fans, and duties below
//! the floors. [`protocol::allowed`] refuses all of these.

mod protocol;
#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo};
use crate::lianli_kept::{self, Command, Kept};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    FanChannel, FanReading, FanSet, OPTION_GROUP_LIGHTING, OutputMode, Resend, Rgb, ZoneInfo,
    ZoneLayout,
};
use hidapi::HidApi;
use protocol::{PACKET_LEN, Ring};
use serde_json::Value;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "lianli_galahad2_trinity";

const fn trinity(name: &'static str, pid: u16) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "Lian Li",
        name,
        vid: 0x0416,
        pid: Some(pid),
        interface: None,
        usage_page: Some(0xFF1B),
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedDevice] = &[
    trinity("Galahad II Trinity Performance", 0x7371),
    trinity("Galahad II Trinity", 0x7373),
];

/// Fan channel ids.
pub const PUMP: &str = "pump";
pub const FANS: &str = "fans";

/// How long the firmware request at open waits for its reply (lian-li-linux's
/// first-contact timeout).
const OPEN_TIMEOUT_MS: i32 = 3000;
/// How long the handshake's reply is waited for (lian-li-linux's).
const REPLY_TIMEOUT_MS: i32 = 200;
/// Replies read while waiting for the one to a request (stale ones, such as the
/// firmware's second reply).
const MAX_REPLIES: usize = 64;
/// LEDs of the pump head's rings, inner then outer.
const INNER_LEDS: usize = 8;
const OUTER_LEDS: usize = 12;
/// The least time between two colour updates. Only lighting that stands still goes
/// out (nobody knows whether the AIO stores each colour), so a moving effect is one
/// colour that fits.
const STILL: Duration = Duration::from_secs(1);
/// After a failed speed read the next waits this long, doubling up to a minute.
const RPM_RETRY: Duration = Duration::from_secs(5);
const RPM_RETRY_MAX: Duration = Duration::from_secs(60);
/// Why no speed goes out yet.
const WAITING: &str = "waiting for the cooler: it hasn't answered since Candela opened it";

const OWN: &str = "AIO's own lighting";
const CANDELA: &str = "Candela colours";
const MODE_HELP: &str = "What the pump head and fan lights show. \"AIO's own lighting\" (the \
    default) sends nothing: the AIO keeps whatever it shows now. Nobody knows whether the AIO \
    writes every light command to its flash memory, which wears out, so Candela sends colours \
    only if you choose \"Candela colours\": one colour for each ring of the pump head and one \
    for the fans, the mean of their LEDs, sent only when it visibly changes and at most once \
    a second.";

/// Opens the AIO and reads its firmware version. Nothing is set until the service
/// sets a channel or "Candela colours" is chosen.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let dev = hid_util::open_device(api, info)?;
    let device_info = DeviceInfo {
        id: hid_util::port_id(DRIVER, info),
        name: entry.name.to_string(),
        vendor: entry.vendor.to_string(),
        kind: DeviceKind::Cooler,
        driver: DRIVER.to_string(),
        location: info.path().to_string_lossy().into_owned(),
        serial: None,
        firmware: None,
        product: None,
    };
    Ok(Box::new(Trinity::open(dev, device_info, OPEN_TIMEOUT_MS)))
}

/// The AIO's handle, through which every packet passes the allow-list.
struct Link<I> {
    io: I,
}

impl<I: HidIo> Link<I> {
    /// The only write: `packet` goes out if [`protocol::allowed`] lets it.
    fn send(&mut self, packet: &[u8; PACKET_LEN]) -> DeviceResult<()> {
        protocol::allowed(packet).map_err(DeviceError::Protocol)?;
        self.io.write(packet)?;
        Ok(())
    }

    /// Sends a request and returns the reply that echoes its command byte.
    fn request(
        &mut self,
        packet: &[u8; PACKET_LEN],
        timeout_ms: i32,
    ) -> DeviceResult<[u8; PACKET_LEN]> {
        self.send(packet)?;
        for _ in 0..MAX_REPLIES {
            let mut buf = [0u8; PACKET_LEN];
            let n = self.io.read_timeout(&mut buf, timeout_ms)?;
            if n > 1 && buf[1] == packet[1] {
                return Ok(buf);
            }
        }
        Err(DeviceError::Protocol(format!(
            "no reply to command {:02X}",
            packet[1]
        )))
    }
}

/// The lighting zones, in frame order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zone {
    Inner,
    Outer,
    Fans,
}

const ZONES: [Zone; 3] = [Zone::Inner, Zone::Outer, Zone::Fans];

impl Zone {
    fn leds(self) -> usize {
        match self {
            Zone::Inner => INNER_LEDS,
            Zone::Outer => OUTER_LEDS,
            Zone::Fans => usize::from(protocol::FAN_LEDS),
        }
    }

    /// The light command showing `color` on this zone.
    fn light(self, color: Rgb) -> [u8; PACKET_LEN] {
        match self {
            Zone::Inner => protocol::pump_light(Ring::Inner, color),
            Zone::Outer => protocol::pump_light(Ring::Outer, color),
            Zone::Fans => protocol::fan_light(color),
        }
    }
}

/// The AIO under host control.
struct Trinity<I> {
    link: Link<I>,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// "Candela colours" chosen: frames are shown.
    candela: bool,
    /// The colour each zone was last sent; `None` when unknown.
    shown: [Option<Rgb>; 3],
    /// The pump's and the fans' speed commands.
    pump: Kept,
    fans: Kept,
    /// Fan and pump speeds from the last handshake while a channel was set.
    rpm: Option<(u16, u16)>,
    rpm_failures: u32,
    rpm_retry_at: Option<Instant>,
    /// A reply that repeats its command (the firmware's or the handshake's) came since
    /// the AIO was opened: only then do speeds go out.
    answered: bool,
}

impl<I: HidIo> Trinity<I> {
    /// Asks for the firmware version, waiting up to `timeout_ms` for the reply; the
    /// AIO is opened without it if none comes.
    fn open(io: I, mut info: DeviceInfo, timeout_ms: i32) -> Self {
        let mut link = Link { io };
        // Two replies: the version, then the build date, which the next request skips.
        let answered = match link.request(&protocol::firmware(), timeout_ms) {
            Ok(reply) => {
                info.firmware = protocol::parse_version(&reply);
                true
            }
            Err(e) => {
                tracing::debug!("{}: no firmware version: {e}", info.name);
                false
            }
        };
        let zones = vec![
            ZoneInfo::new("Pump head · inner ring", INNER_LEDS, ZoneLayout::Ring),
            ZoneInfo::new("Pump head · outer ring", OUTER_LEDS, ZoneLayout::Ring),
            ZoneInfo::new("Fans", usize::from(protocol::FAN_LEDS), ZoneLayout::Linear),
        ];
        Self {
            link,
            info,
            zones,
            candela: false,
            shown: [None; 3],
            pump: Kept::default(),
            fans: Kept::default(),
            rpm: None,
            rpm_failures: 0,
            rpm_retry_at: None,
            answered,
        }
    }

    /// Whether speeds may go out: the AIO has answered since it was opened. If it
    /// hasn't, the handshake is asked (unless a failed read asks to wait); an AIO that is
    /// gone is an error.
    fn identified(&mut self) -> DeviceResult<bool> {
        if !self.answered
            && let Err(e @ DeviceError::Disconnected) = self.read_rpm()
        {
            return Err(e);
        }
        Ok(self.answered)
    }

    /// Writes `cmd` to the pump or the fans.
    fn write_speed(&mut self, pump: bool, cmd: Command) -> DeviceResult<()> {
        let packet = match (pump, cmd) {
            (true, Command::Duty(d)) => protocol::pump_duty(d),
            (true, Command::Hardware) => protocol::pump_hand_back(),
            (false, Command::Duty(d)) => protocol::fan_duty(d),
            (false, Command::Hardware) => {
                return Err(DeviceError::Unsupported(
                    "the fans can't be handed back".into(),
                ));
            }
        };
        let kept = if pump { &mut self.pump } else { &mut self.fans };
        kept.forget();
        self.link.send(&packet)?;
        // Only noted once it went out, so a failed write is retried.
        kept.wrote(cmd, Instant::now());
        Ok(())
    }

    /// Asks the handshake for the speeds, unless a failed read asks to wait. The error
    /// is only for a caller that must know the AIO is gone.
    fn read_rpm(&mut self) -> DeviceResult<()> {
        if self.rpm_retry_at.is_some_and(|t| Instant::now() < t) {
            return Ok(());
        }
        let read = self.link.request(&protocol::handshake(), REPLY_TIMEOUT_MS);
        if let Err(e @ DeviceError::Disconnected) = read {
            return Err(e);
        }
        match read
            .ok()
            .and_then(|reply| protocol::parse_handshake(&reply))
        {
            Some(speeds) => {
                self.rpm = Some(speeds);
                self.rpm_failures = 0;
                self.rpm_retry_at = None;
                self.answered = true;
            }
            None => {
                tracing::debug!("{}: speed read failed", self.info.name);
                self.rpm = None;
                let wait = RPM_RETRY.saturating_mul(1 << self.rpm_failures.min(4));
                self.rpm_failures += 1;
                self.rpm_retry_at = Some(Instant::now() + wait.min(RPM_RETRY_MAX));
            }
        }
        Ok(())
    }
}

/// The duty Candela writes for `percent`: rounded, at least `low` (unknown means
/// full speed).
fn duty(percent: f32, low: u8) -> u8 {
    if percent.is_nan() {
        return 100;
    }
    percent.round().clamp(f32::from(low), 100.0) as u8
}

impl<I: HidIo> Device for Trinity<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            output: OutputMode::Still { min_interval_ms: STILL.as_millis() as u32 },
            keepalive_ms: None,
            notes: vec![
                "Experimental: not yet tested on real hardware.".into(),
                "Still colours only: a moving effect shows as one colour that stands still, \
                 because nobody knows whether the AIO stores every colour in its flash memory."
                    .into(),
                "Sends no colours until you choose \"Candela colours\" in its options; by \
                 default the AIO keeps its own lighting."
                    .into(),
                "Each ring of the pump head and the fans show one colour each (the AIO takes \
                 one colour per zone), sent only when it visibly changes and at most once a \
                 second: nobody knows whether the AIO writes light commands to its flash \
                 memory. When Candela stops, the lights keep the last colours."
                    .into(),
                format!(
                    "Pump and fan speed are fan-control channels. Nothing is sent to them until \
                     you choose a mode in Fan control. The AIO keeps the last speed it was \
                     given even after a power cut and doesn't speed up by itself, so the pump \
                     never runs below {} % and the fans below {} %, no speed is sent before the \
                     AIO has answered, a speed is only sent when it changes, and when Candela \
                     stops the pump gets its exit setting (100 % \
                     unless you choose the motherboard header) and the fans theirs (100 % \
                     unless you choose another speed: the AIO can't hand them to the \
                     motherboard).",
                    protocol::PUMP_FLOOR,
                    protocol::FAN_MIN
                ),
            ],
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.shown = [None; 3];
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let total = self.total_leds();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!(
                "expected {total} colours, got {}",
                colors.len()
            )));
        }
        if !self.candela {
            return Ok(());
        }
        let mut rest = colors;
        for (i, zone) in ZONES.into_iter().enumerate() {
            let (leds, tail) = rest.split_at(zone.leds());
            rest = tail;
            let color = lianli_kept::average(leds);
            if self.shown[i].is_some_and(|c| !lianli_kept::visibly_different(c, color)) {
                continue;
            }
            self.shown[i] = None;
            self.link.send(&zone.light(color))?;
            self.shown[i] = Some(color);
        }
        Ok(())
    }

    /// Only visible changes are sent, and only once.
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn options(&self) -> Vec<DeviceOption> {
        vec![
            DeviceOption::choice(
                "mode",
                "Lighting",
                MODE_HELP,
                &[OWN, CANDELA],
                if self.candela { CANDELA } else { OWN },
                OWN,
            )
            .in_group(OPTION_GROUP_LIGHTING),
        ]
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        if key != "mode" {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        }
        let option = self.options().swap_remove(0);
        let candela = option.check(value)?.as_str() == Some(CANDELA);
        if candela != self.candela {
            // Nothing is sent now: the next frame shows Candela's colours; going back
            // leaves the lights as they are.
            self.candela = candela;
            self.shown = [None; 3];
        }
        Ok(())
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        // Once the AIO has answered (at the opening, or a handshake the next set asks),
        // a duty or the pump's hand-back goes out at once: the emergency service
        // rescues both with one set (`the_emergency_service_rescues_both_with_one_set`).
        vec![
            FanChannel::pump(PUMP, "Pump", f32::from(protocol::PUMP_FLOOR))
                .kept_without_power()
                .rescued_by_one_set(),
            FanChannel::fan(FANS, "Fans", 1)
                .with_min_duty(f32::from(protocol::FAN_MIN))
                .without_hand_back()
                .kept_without_power()
                .rescued_by_one_set(),
        ]
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let pump = match channel {
            PUMP => true,
            FANS => false,
            _ => {
                return Err(DeviceError::Unsupported(format!(
                    "no fan channel {channel}"
                )));
            }
        };
        let low = if pump {
            protocol::PUMP_FLOOR
        } else {
            protocol::FAN_MIN
        };
        let want = match set {
            FanSet::Duty(d) => Command::Duty(duty(d, low)),
            FanSet::Hardware if pump => Command::Hardware,
            FanSet::Hardware => {
                return Err(DeviceError::Unsupported(
                    "the fans can't be handed back".into(),
                ));
            }
            FanSet::Release => {
                // The exit setting the service just sent goes out now if it was held
                // back; then no more writes or speed reads for the channel.
                let held = (if pump { self.pump } else { self.fans }).settle();
                if let Some(cmd) = held {
                    self.write_speed(pump, cmd)?;
                }
                let kept = if pump { &mut self.pump } else { &mut self.fans };
                kept.release();
                return Ok(());
            }
        };
        if !self.identified()? {
            // Nothing is noted either: the service asks again.
            return Err(DeviceError::Unsupported(WAITING.into()));
        }
        let kept = if pump { &mut self.pump } else { &mut self.fans };
        kept.want = Some(want);
        if let Some(cmd) = kept.due(Instant::now()) {
            self.write_speed(pump, cmd)?;
        }
        Ok(())
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        // The AIO is only asked while Candela sets a channel.
        if self.pump.managed() || self.fans.managed() {
            let _ = self.read_rpm();
        } else {
            self.rpm = None;
        }
        let duty = |k: &Kept| match k.written() {
            Some(Command::Duty(d)) if k.managed() => Some(f32::from(d)),
            _ => None,
        };
        vec![
            FanReading::new(
                PUMP,
                self.rpm.map(|(_, pump)| u32::from(pump)),
                duty(&self.pump),
            ),
            FanReading::new(
                FANS,
                self.rpm.map(|(fans, _)| u32::from(fans)),
                duty(&self.fans),
            ),
        ]
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // Nothing to hand back for the lighting (see the module docs); the speeds are
        // handed back by the service, channel by channel.
        self.shown = [None; 3];
        Ok(())
    }
}

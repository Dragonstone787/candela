//! Lian Li UNI FAN TL controller (`0416:7372`): four ports of daisy-chained UNI FAN
//! TL fans, each fan with its own speed and lighting. The UNI FAN TL LCD fans plug
//! into this controller too; their speed and lighting go through it, their screens
//! (`04fc:7393`) are not part of this driver.
//!
//! **Experimental**, untested on real hardware. Ported from lian-li-linux
//! (<https://github.com/sgtaziz/lian-li-linux>, commit 09b7ffecc8, whose README lists
//! the TL controller as tested): `crates/lianli-devices/src/tl_fan/` (`mod.rs`,
//! `controller.rs`, `port_rgb.rs`). Its licence:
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
//! # The hardware
//!
//! The controller is opened on its vendor interface (usage page `0xFF1B`, as
//! lian-li-linux does). Every message is a 64-byte output report
//! `01 cmd 00 00 00 len data…` (see [`protocol`]); requests are answered with a
//! report echoing the command byte. The controller finds its fans itself: the
//! handshake (`A1`) lists every fan with its port, its place on the chain and its
//! speed. Candela asks for the firmware version (`A6`) and the handshake when it opens
//! the controller and keeps the fans it found then: one zone per fan, one fan channel
//! per port with fans.
//!
//! # Lighting
//!
//! lian-li-linux shows direct colours on this controller as one static colour per fan
//! (`A3`: static effect, full brightness, one colour), not LED by LED. Nobody knows
//! whether the controller writes each light command to its flash memory, so, as on
//! Candela's Galahad II LCD, nothing is sent until the user chooses "Candela colours"
//! in the device's options: then it only gets lighting that stands still
//! ([`OutputMode::Still`]), and each fan the mean colour of its LEDs, only when it
//! visibly changes, at most once a second. When Candela stops, the fans keep the
//! last colour (lian-li-linux hands nothing back either).
//!
//! # Fan speed
//!
//! Each port with fans is a fan channel (`port1` to `port4`); its speed is the slowest
//! of its fans' speeds from the handshake (so that one that stands still shows), which is asked about once a second while
//! Candela sets at least one port. Nothing about speed is sent for a port until the
//! service sets it:
//! - a duty: motherboard PWM sync off for each fan of the port (`B1`, when it was
//!   not already off), then each fan's duty (`AA`, at least [`protocol::MIN_DUTY`] %);
//! - hand back: motherboard PWM sync on for each fan of the port (`B1`).
//!
//! Whether the controller keeps a duty over a power cut is not known; it is treated
//! like the Galahad II Trinity, which does ([`crate::lianli_kept`]): a command goes
//! out only when it changes, small changes are thinned out, and nothing is refreshed.
//!
//! # What is never sent
//!
//! The fan-group setup lian-li-linux sends when it starts (`AD`) and its merged
//! groups, group lighting (`B0`), the controller's own effects, brightness levels and
//! effect speeds, motherboard ARGB sync on the light command, fan and port directions
//! (`AE`, `AF`), the test light and port blink (`B3`, `B4`), and duties below the
//! floor. [`protocol::allowed`] refuses all of these.

mod protocol;
#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo};
use crate::lianli_kept::{self, Command, Kept};
use candela_core::{
    Attached, AttachedChannel, AttachedDevice, AttachedFan, Capabilities, Detection, Device,
    DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult, FanChannel, FanFound,
    FanReading, FanSet, OPTION_GROUP_LIGHTING, OutputMode, Resend, Rgb, ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;
use protocol::{PACKET_LEN, PORTS};
use serde_json::Value;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "lianli_tl_fan";

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "Lian Li",
    name: "UNI FAN TL Controller",
    vid: 0x0416,
    pid: Some(0x7372),
    interface: None,
    usage_page: Some(0xFF1B),
    usage: None,
    collection: None,
    experimental: true,
}];

/// How long the requests at open wait for each reply (lian-li-linux's first-contact
/// timeout).
const OPEN_TIMEOUT_MS: i32 = 3000;
/// How long other replies are waited for (lian-li-linux's).
const REPLY_TIMEOUT_MS: i32 = 100;
/// Replies read while waiting for the one to a request: stale ones, and the
/// acknowledgements of light commands, which aren't waited for (lian-li-linux sends
/// those without reading and empties the queue before each request instead).
const MAX_REPLIES: usize = 64;
/// LEDs on a TL fan (lian-li-linux's `LEDS_PER_FAN`).
const LEDS_PER_FAN: usize = 20;
/// The least time between two colour updates. Only lighting that stands still goes
/// out (nobody knows whether the controller stores each colour), so a moving effect
/// is one colour that fits.
const STILL: Duration = Duration::from_secs(1);
/// After a failed speed read the next waits this long, doubling up to a minute.
const RPM_RETRY: Duration = Duration::from_secs(5);
const RPM_RETRY_MAX: Duration = Duration::from_secs(60);

const OWN: &str = "Controller's own lighting";
const CANDELA: &str = "Candela colours";
const MODE_HELP: &str = "What the fans' lights show. \"Controller's own lighting\" (the \
    default) sends nothing: the fans keep whatever they show now. Nobody knows whether the \
    controller writes every light command to its flash memory, which wears out, so Candela \
    sends colours only if you choose \"Candela colours\": one colour per fan, the mean of \
    its LEDs, sent only when it visibly changes and at most once a second.";

/// Opens the controller and asks it which fans it has. Nothing is set until the
/// service sets a fan channel or "Candela colours" is chosen.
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
        kind: DeviceKind::Fan,
        driver: DRIVER.to_string(),
        location: info.path().to_string_lossy().into_owned(),
        serial: None,
        firmware: None,
        product: None,
    };
    let controller = TlFan::open(dev, device_info, OPEN_TIMEOUT_MS)
        .map_err(|e| format!("{}: handshake failed: {e}", entry.name))?;
    Ok(Box::new(controller))
}

/// The controller's handle, through which every packet passes the allow-list.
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

    /// Sends a setting and reads its acknowledgement, as lian-li-linux does (one that
    /// doesn't come is no error).
    fn command(&mut self, packet: &[u8; PACKET_LEN]) -> DeviceResult<()> {
        self.send(packet)?;
        let mut buf = [0u8; PACKET_LEN];
        match self.io.read_timeout(&mut buf, REPLY_TIMEOUT_MS) {
            Ok(_) | Err(DeviceError::Timeout) => Ok(()),
            Err(e) => Err(e),
        }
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

/// The controller under host control.
struct TlFan<I> {
    link: Link<I>,
    info: DeviceInfo,
    /// Fans on each port, from the handshake at open.
    counts: [u8; PORTS],
    zones: Vec<ZoneInfo>,
    /// "Candela colours" chosen: frames are shown.
    candela: bool,
    /// The colour each fan (zone) was last sent; `None` when unknown.
    shown: Vec<Option<Rgb>>,
    /// Each port's speed command: what Candela wants, what was written.
    kept: [Kept; PORTS],
    /// Each port's slowest fan speed from the last handshake while a port was set.
    rpm: [Option<u32>; PORTS],
    rpm_failures: u32,
    rpm_retry_at: Option<Instant>,
}

/// Fan channel id of port `port` (0-based).
fn channel_id(port: usize) -> String {
    format!("port{}", port + 1)
}

/// The port of fan channel `port1`..`port4`.
fn channel_port(channel: &str) -> Option<usize> {
    let n: usize = channel.strip_prefix("port")?.parse().ok()?;
    (1..=PORTS).contains(&n).then(|| n - 1)
}

/// Each port's slowest speed over the fans a handshake lists for it, so that one
/// that stands still shows (`None` for a port without fans).
fn port_rpm(fans: &[protocol::Fan]) -> [Option<u32>; PORTS] {
    let mut out = [None; PORTS];
    for (port, slot) in out.iter_mut().enumerate() {
        *slot = fans
            .iter()
            .filter(|f| usize::from(f.port) == port)
            .map(|f| u32::from(f.rpm))
            .min();
    }
    out
}

impl<I: HidIo> TlFan<I> {
    /// Reads the firmware version (if the controller answers) and the handshake (it
    /// must), waiting up to `timeout_ms` for each reply.
    fn open(io: I, mut info: DeviceInfo, timeout_ms: i32) -> DeviceResult<Self> {
        let mut link = Link { io };
        // Two replies: the version, then the build date, which the next request skips.
        match link.request(&protocol::product_info(), timeout_ms) {
            Ok(reply) => info.firmware = protocol::parse_version(&reply),
            Err(e) => tracing::debug!("{}: no firmware version: {e}", info.name),
        }
        let reply = link.request(&protocol::handshake(), timeout_ms)?;
        let fans = protocol::parse_handshake(&reply)
            .ok_or_else(|| DeviceError::Protocol("unreadable handshake reply".into()))?;
        let counts = protocol::fan_counts(&fans);
        tracing::info!("{}: fans on ports 1-4: {counts:?}", info.name);
        let zones: Vec<ZoneInfo> = (0..PORTS)
            .flat_map(|p| (0..counts[p]).map(move |f| (p, f)))
            .map(|(p, f)| {
                ZoneInfo::new(
                    format!("Port {} · Fan {}", p + 1, f + 1),
                    LEDS_PER_FAN,
                    ZoneLayout::Ring,
                )
            })
            .collect();
        Ok(Self {
            link,
            info,
            counts,
            shown: vec![None; zones.len()],
            zones,
            candela: false,
            kept: [Kept::default(); PORTS],
            rpm: [None; PORTS],
            rpm_failures: 0,
            rpm_retry_at: None,
        })
    }

    /// Writes `cmd` to every fan of `port`.
    fn write_speed(&mut self, port: usize, cmd: Command) -> DeviceResult<()> {
        let (p, fans) = (port as u8, self.counts[port]);
        let had = self.kept[port].forget();
        match cmd {
            Command::Duty(duty) => {
                if !matches!(had, Some(Command::Duty(_))) {
                    for f in 0..fans {
                        self.link.command(&protocol::mb_sync(p, f, false))?;
                    }
                }
                for f in 0..fans {
                    self.link.command(&protocol::speed(p, f, duty))?;
                }
            }
            Command::Hardware => {
                for f in 0..fans {
                    self.link.command(&protocol::mb_sync(p, f, true))?;
                }
            }
        }
        // Only noted once every fan has it, so a failed write is retried in full.
        self.kept[port].wrote(cmd, Instant::now());
        Ok(())
    }

    /// Asks the handshake for the fan speeds, unless a failed read asks to wait.
    fn read_rpm(&mut self) {
        if self.rpm_retry_at.is_some_and(|t| Instant::now() < t) {
            return;
        }
        let read = self.link.request(&protocol::handshake(), REPLY_TIMEOUT_MS);
        match read
            .ok()
            .and_then(|reply| protocol::parse_handshake(&reply))
        {
            Some(fans) => {
                self.rpm = port_rpm(&fans);
                self.rpm_failures = 0;
                self.rpm_retry_at = None;
            }
            None => {
                tracing::debug!("{}: speed read failed", self.info.name);
                self.rpm = [None; PORTS];
                let wait = RPM_RETRY.saturating_mul(1 << self.rpm_failures.min(4));
                self.rpm_failures += 1;
                self.rpm_retry_at = Some(Instant::now() + wait.min(RPM_RETRY_MAX));
            }
        }
    }
}

impl<I: HidIo> Device for TlFan<I> {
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
                "Sends no colours until you choose \"Candela colours\" in its options; by \
                 default the fans keep their own lighting."
                    .into(),
                "Still colours only: a moving effect shows as one colour that stands still, \
                 because nobody knows whether the controller stores every colour in its flash \
                 memory."
                    .into(),
                "Each fan shows one colour (the controller takes one colour per fan), sent only \
                 when it visibly changes and at most once a second. When Candela stops, the \
                 fans keep the last colour."
                    .into(),
                format!(
                    "Fan speed: each port with fans is a fan-control channel (Port 1 to 4). \
                     Nothing is sent to a port's speed until you choose a mode for it in Fan \
                     control; Candela never sends less than {} %, and a speed only when it \
                     changes.",
                    protocol::MIN_DUTY
                ),
                format!("The fans are found when Candela opens the controller. {}", crate::hid_util::FANS_CHANGED),
            ],
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.shown.fill(None);
        // The controller may have lost power (sleep): what it was last told about
        // its ports' speeds isn't known any more, so the next speed is written.
        self.kept = [Kept::default(); PORTS];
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
        let fans: Vec<(u8, u8)> = (0..PORTS as u8)
            .flat_map(|p| (0..self.counts[usize::from(p)]).map(move |f| (p, f)))
            .collect();
        for (zone, (&(port, fan), leds)) in fans.iter().zip(colors.chunks(LEDS_PER_FAN)).enumerate()
        {
            let color = lianli_kept::average(leds);
            if self.shown[zone].is_some_and(|c| !lianli_kept::visibly_different(c, color)) {
                continue;
            }
            // Sent without waiting for an answer, as lian-li-linux sends direct colours.
            self.shown[zone] = None;
            self.link.send(&protocol::static_light(port, fan, color))?;
            self.shown[zone] = Some(color);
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
            // leaves the fans as they are.
            self.candela = candela;
            self.shown.fill(None);
        }
        Ok(())
    }

    /// One channel per port with fans: the speed is set fan by fan, all alike.
    fn fan_channels(&self) -> Vec<FanChannel> {
        (0..PORTS)
            .filter(|&p| self.counts[p] > 0)
            .map(|p| {
                // Opened, the controller takes a duty or the hand-back at once, and a
                // release sends nothing after it: the emergency service rescues a port
                // with one set (`the_emergency_service_rescues_ports_with_one_set`).
                FanChannel::fan(channel_id(p), format!("Port {}", p + 1), self.counts[p])
                    .with_min_duty(f32::from(protocol::MIN_DUTY))
                    .rescued_by_one_set()
            })
            .collect()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let port = channel_port(channel)
            .filter(|&p| self.counts[p] > 0)
            .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))?;
        let want = match set {
            FanSet::Duty(d) if d.is_nan() => Command::Duty(100),
            FanSet::Duty(d) => {
                Command::Duty(d.round().clamp(f32::from(protocol::MIN_DUTY), 100.0) as u8)
            }
            FanSet::Hardware => Command::Hardware,
            FanSet::Release => {
                // The exit setting the service just sent goes out now if it was held
                // back; then no more writes or speed reads for the port.
                if let Some(cmd) = self.kept[port].settle() {
                    self.write_speed(port, cmd)?;
                }
                self.kept[port].release();
                return Ok(());
            }
        };
        self.kept[port].want = Some(want);
        if let Some(cmd) = self.kept[port].due(Instant::now()) {
            self.write_speed(port, cmd)?;
        }
        Ok(())
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        // The controller is only asked while Candela sets at least one port.
        if self.kept.iter().any(Kept::managed) {
            self.read_rpm();
        } else {
            self.rpm = [None; PORTS];
        }
        (0..PORTS)
            .filter(|&p| self.counts[p] > 0)
            .map(|p| {
                let duty = match self.kept[p].written() {
                    Some(Command::Duty(d)) if self.kept[p].managed() => Some(f32::from(d)),
                    _ => None,
                };
                FanReading::new(channel_id(p), self.rpm[p], duty)
            })
            .collect()
    }

    fn detection(&self) -> Detection {
        Detection::READS
    }

    /// The handshake again, a read (attached-device-detection.md 4.6, golden packet
    /// D7): every fan the controller found, by port and place in the chain.
    fn detect_attached(&mut self) -> DeviceResult<Attached> {
        let reply = self.link.request(&protocol::handshake(), REPLY_TIMEOUT_MS)?;
        let fans = protocol::parse_handshake(&reply)
            .ok_or_else(|| DeviceError::Protocol("unreadable handshake reply".into()))?;
        let counts = protocol::fan_counts(&fans);
        let mut found = Attached::default();
        for (port, &n) in counts.iter().enumerate() {
            let n = usize::from(n);
            let name = format!("Port {}", port + 1);
            let devices = match n {
                0 => Vec::new(),
                _ => vec![AttachedDevice::new("UNI FAN TL", Some(LEDS_PER_FAN)).times(n)],
            };
            found.channels.push(AttachedChannel::of(name.clone(), devices));
            let kind = if n == 0 { FanFound::Nothing } else { FanFound::Fan };
            found.fans.push(AttachedFan::new(name, kind).counted(n));
        }
        if counts != self.counts {
            found.notes.push(format!(
                "This isn't what it reported when Candela opened it. {}",
                crate::hid_util::FANS_CHANGED
            ));
        }
        Ok(found)
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // Nothing to hand back for the lighting (see the module docs); fan speed is
        // handed back by the service, channel by channel.
        self.shown.fill(None);
        Ok(())
    }
}

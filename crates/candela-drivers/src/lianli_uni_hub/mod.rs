//! Lian Li UNI HUB for UNI FAN SL, AL, SL V2 and AL V2 fans (`0cf2:a100`, `a101`,
//! `a103`, `a104`): the wired hubs of the fans before the SL-INF, whose hub has a
//! driver of its own (`lianli_uni_hub_slinf`, the same ENE chip family).
//!
//! **Experimental**, untested on real hardware. Ported from lian-li-linux
//! (<https://github.com/sgtaziz/lian-li-linux>, commit 09b7ffecc8, whose README lists
//! the "UNI FAN SL / AL / SL Infinity / SL V2 / AL V2" hubs as tested):
//! `crates/lianli-devices/src/ene6k77/` (`mod.rs`, `model.rs`, `controller.rs`), and
//! cross-checked with uni-sync (<https://github.com/EightB1ts/uni-sync>, commit
//! 05f3946, `src/devices/mod.rs`), which sends the same speed and PWM-sync bytes
//! and gives the lowest duties. Their licences:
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
//! ```text
//! MIT License
//!
//! Copyright (c) 2023 Cameron Halter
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
//! Four fan groups ("ports" in L-Connect), each chaining up to four fans (six on the
//! V2 hubs), at most 16 in all. An SL fan has one 16-LED ring, sent on LED port `g`; an AL fan an
//! 8-LED inner ring on LED port `2g` and a 12-LED outer ring on `2g + 1`. The hub
//! can't tell how many fans are chained, so the `fans_1` to `fans_4` options set it
//! (three on port 1 until set, the usual pack). Every fan is a zone; where its LEDs
//! sit isn't known from the sources, so SL fans are a row of 16 and AL fans two
//! rings starting at the top (a guess). The hub is opened on its first HID
//! interface, as lian-li-linux does; every UNI hub reports the same serial number,
//! so the device id comes from the USB port.
//!
//! # Live frames
//!
//! lian-li-linux shows direct colours with the static effect: an LED port's colours
//! (one per LED, for every fan the group can chain) as an output report
//! `E0 30+p R B G …`, then the effect `E0 10+p 01 00 00 00`, pausing 20 ms after
//! each report (its pacing; the hub never answers). Candela sends that for every
//! LED port whose colours changed, after telling a group its fan count once, before
//! its first update and again when the count changes. lian-li-linux also sends the
//! fan count and a commit (`E0 60 00 01`, `… 04` on the SL V2) after every effect
//! change; Candela leaves the commit out, as it does on the SL-INF hub, where the
//! static effect alone shows the colours.
//!
//! Red + green + blue of every LED is capped at 460, as on the SL-INF hub (OpenRGB's
//! limit there, probably the hub's power budget): full white draws more than a hub
//! full of fans may give.
//!
//! # What is never sent
//!
//! The hub's own effects (rainbow, breathing, meteor and the rest) and the commit:
//! no source says whether the hub keeps them over a power cut. Motherboard ARGB sync
//! (`E0 10 30|41|61 …`): a setting that hands the lighting to the motherboard.
//! Merging ports, effect speeds, directions and brightness levels, and the firmware
//! request. `stop` sends nothing either: the hub keeps Candela's last colours until
//! it loses power, as lian-li-linux leaves it. Everything goes through
//! [`protocol::allowed`], which refuses all of these.
//!
//! # Fan speed
//!
//! Each port with fans is a fan channel (`port1` to `port4`) with one tachometer.
//! Nothing about speed is sent for a port until the service sets it, so by default
//! the hub keeps following the motherboard (or whatever it did before):
//! - a duty: motherboard PWM sync off for the group, then its duty (`E0 20+g 00 d`,
//!   at least uni-sync's lowest byte: 42 % on SL and AL, 12 % on the V2 hubs),
//!   again when it changes and every 5 s (lian-li-linux sends it every second; the
//!   SL-INF hub of the same family is said to fall back to PWM control without);
//! - hand back: PWM sync on for the group (`E0 10 31|42|62 mask`), once.
//!
//! While at least one port is set, the speeds are read about once a second:
//! `E0 50 00`, then input report `E0` on request, waiting at most
//! [`RPM_READ_LIMIT`]; after a failed read, less often.
//! Lighting `stop` leaves fan speed alone; the service sends each port's exit
//! setting itself.

mod protocol;
#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo};
use crate::lianli_uni_hub_slinf::{MAX_LED_LIMIT, cap};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    FanChannel, FanReading, FanSet, OPTION_GROUP_LAYOUT, Rgb, ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;
use protocol::{GROUPS, Model, Out};
use serde_json::Value;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "lianli_uni_hub";

const fn hub(name: &'static str, pid: u16) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "Lian Li",
        name,
        vid: 0x0CF2,
        pid: Some(pid),
        interface: None,
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// Devices handled by this driver: the first HID interface of each (lian-li-linux
/// opens these hubs without a usage-page filter).
pub const SUPPORTED: &[SupportedDevice] = &[
    hub("UNI HUB SL", 0xA100),
    hub("UNI HUB AL", 0xA101),
    hub("UNI HUB SL V2", 0xA103),
    hub("UNI HUB AL V2", 0xA104),
];

/// Pause after every report: lian-li-linux's `CMD_DELAY`, the hub's only flow
/// control.
const PACKET_GAP: Duration = Duration::from_millis(20);
/// Frame-rate ceiling: lian-li-linux's for wired frames. The pauses keep it lower with
/// more than one ring ([`UniHub::max_fps`]).
const MAX_FPS: f32 = 20.0;
/// A group's duty is sent again this often while it is unchanged.
const SPEED_KEEPALIVE: Duration = Duration::from_secs(5);
/// After a failed speed read the next waits this long, doubling up to a minute.
const RPM_RETRY: Duration = Duration::from_secs(5);
const RPM_RETRY_MAX: Duration = Duration::from_secs(60);
/// The longest a speed read may hold the lighting and fan commands up where the
/// request can be cancelled (Windows), as on the SL-INF hub.
const RPM_READ_LIMIT: Duration = Duration::from_millis(50);
/// Fans a hub takes in all (Lian Li's limit, also on the V2 hubs with six a port).
const MAX_FANS: u8 = 16;
/// Fans on each port before the user sets them: the usual pack of three on port 1.
const DEFAULT_FANS: [u8; GROUPS] = [3, 0, 0, 0];
const FANS_HELP: &str = "How many fans are chained on this port of the hub (fan 1 is the one \
    the hub's cable plugs into), at most 16 on all four. The hub cannot detect them. 0 \
    leaves the port alone.";

/// Opens the hub. Nothing is sent until the first frame or fan setting.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let model = entry
        .pid
        .and_then(Model::from_pid)
        .ok_or_else(|| format!("{} is not a hub this driver knows", entry.name))?;
    let dev = hid_util::open_device(api, info)?;
    let device_info = DeviceInfo {
        // All UNI hubs share one serial number: key the id on the USB port.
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
    // Speeds come back as an input report on request, which needs a second handle on
    // Windows.
    let io = hid_util::with_input_reports(dev, info);
    Ok(Box::new(UniHub::new(io, device_info, model)))
}

/// The hub's handle, through which every report passes the allow-list.
struct Link<I> {
    io: I,
    model: Model,
    /// Pause after each report (tests count it instead of waiting).
    gap: Duration,
    sleep: fn(Duration),
}

impl<I: HidIo> Link<I> {
    /// The only write: `out` goes out if [`protocol::allowed`] lets it, then the
    /// pause.
    fn send(&mut self, out: Out<'_>) -> DeviceResult<()> {
        protocol::allowed(self.model, out).map_err(DeviceError::Protocol)?;
        match out {
            Out::Feature(b) => self.io.send_feature_report(b)?,
            Out::Output(b) => {
                self.io.write(b)?;
            }
        }
        if !self.gap.is_zero() {
            (self.sleep)(self.gap);
        }
        Ok(())
    }

    /// Asks for an input report (a read).
    fn input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.io.get_input_report_within(buf, RPM_READ_LIMIT)
    }
}

/// What Candela does with a group's fan speed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Speed {
    /// Not set since the hub was opened, or released: no fan I/O for it.
    Untouched,
    /// Off motherboard sync, at this duty (percent).
    Duty(u8),
    /// Handed back to the motherboard's PWM signal.
    Hardware,
}

/// The hub under host control.
struct UniHub<I> {
    link: Link<I>,
    info: DeviceInfo,
    model: Model,
    /// Fans on each group, set by the user.
    fans: [u8; GROUPS],
    zones: Vec<ZoneInfo>,
    /// Bytes last sent to each LED port; `None` when unknown.
    sent: Vec<Option<Vec<u8>>>,
    /// The fan count each group was last told; `None` when unknown.
    count_sent: [Option<u8>; GROUPS],
    /// Each group's fan speed as last sent, and when.
    speed: [Speed; GROUPS],
    speed_sent: [Option<Instant>; GROUPS],
    /// The handle can't ask for input reports: speeds aren't read.
    no_rpm: bool,
    rpm_failures: u32,
    rpm_retry_at: Option<Instant>,
}

/// Option key of port `port` (0-based).
fn fans_key(port: usize) -> String {
    format!("fans_{}", port + 1)
}

/// Fan channel id of port `port` (0-based).
fn channel_id(port: usize) -> String {
    format!("port{}", port + 1)
}

/// The group of fan channel `port1`..`port4`.
fn channel_group(channel: &str) -> Option<usize> {
    let n: usize = channel.strip_prefix("port")?.parse().ok()?;
    (1..=GROUPS).contains(&n).then(|| n - 1)
}

/// One fan's LED layout: SL fans a row (where the 16 LEDs sit isn't known), AL fans
/// their inner ring then their outer ring, each from the top, clockwise (a guess).
fn fan_layout(model: Model) -> ZoneLayout {
    match model.rings() {
        [_] => ZoneLayout::Linear,
        rings => {
            let mut points = Vec::new();
            for (ring, &n) in rings.iter().enumerate() {
                let r = if ring == 0 { 0.2 } else { 0.45 };
                for i in 0..n {
                    let a = TAU * i as f32 / n as f32;
                    points.push([0.5 + r * a.sin(), 0.5 - r * a.cos()]);
                }
            }
            ZoneLayout::Points { points }
        }
    }
}

impl<I: HidIo> UniHub<I> {
    fn new(io: I, info: DeviceInfo, model: Model) -> Self {
        let mut hub = Self {
            link: Link {
                io,
                model,
                gap: PACKET_GAP,
                sleep: std::thread::sleep,
            },
            info,
            model,
            fans: DEFAULT_FANS,
            zones: Vec::new(),
            sent: vec![None; GROUPS * model.rings().len()],
            count_sent: [None; GROUPS],
            speed: [Speed::Untouched; GROUPS],
            speed_sent: [None; GROUPS],
            no_rpm: false,
            rpm_failures: 0,
            rpm_retry_at: None,
        };
        hub.build_zones();
        hub
    }

    /// A zone per fan, port by port.
    fn build_zones(&mut self) {
        let layout = fan_layout(self.model);
        self.zones = (0..GROUPS)
            .flat_map(|p| (0..usize::from(self.fans[p])).map(move |f| (p, f)))
            .map(|(p, f)| {
                ZoneInfo::new(
                    format!("Port {} · Fan {}", p + 1, f + 1),
                    self.model.leds_per_fan(),
                    layout.clone(),
                )
            })
            .collect();
    }

    /// Tells `group` it has `fans` fans, unless it was last told so.
    fn send_count(&mut self, group: usize, fans: u8) -> DeviceResult<()> {
        if self.count_sent[group] == Some(fans) {
            return Ok(());
        }
        self.count_sent[group] = None;
        self.link.send(Out::Feature(&protocol::fan_count(
            self.model,
            group as u8,
            fans,
        )))?;
        self.count_sent[group] = Some(fans);
        Ok(())
    }

    /// Sends a group's fan setting: PWM sync off then the duty, or PWM sync on.
    fn send_speed(&mut self, group: usize, speed: Speed) -> DeviceResult<()> {
        let (model, g) = (self.model, group as u8);
        match speed {
            Speed::Untouched => {}
            Speed::Duty(duty) => {
                self.link
                    .send(Out::Feature(&protocol::pwm_sync(model, g, false)))?;
                self.link
                    .send(Out::Feature(&protocol::speed(model, g, duty)))?;
            }
            Speed::Hardware => self
                .link
                .send(Out::Feature(&protocol::pwm_sync(model, g, true)))?,
        }
        Ok(())
    }

    /// The four groups' speeds, or `None` when they can't be read (now).
    fn read_rpm(&mut self) -> Option<[Option<u16>; GROUPS]> {
        if self.no_rpm || self.rpm_retry_at.is_some_and(|t| Instant::now() < t) {
            return None;
        }
        let mut buf = [0u8; protocol::INPUT_LEN];
        buf[0] = protocol::REPORT_ID;
        let read = self
            .link
            .send(Out::Feature(&protocol::rpm_request()))
            .and_then(|()| self.link.input_report(&mut buf));
        match read {
            Ok(n) => {
                self.rpm_failures = 0;
                self.rpm_retry_at = None;
                protocol::parse_rpm(self.model, &buf[..n.min(buf.len())])
            }
            Err(DeviceError::Unsupported(e)) => {
                tracing::info!("{}: fan speeds can't be read here: {e}", self.info.name);
                self.no_rpm = true;
                None
            }
            Err(e) => {
                tracing::debug!("{}: speed read failed: {e}", self.info.name);
                let wait = RPM_RETRY.saturating_mul(1 << self.rpm_failures.min(4));
                self.rpm_failures += 1;
                self.rpm_retry_at = Some(Instant::now() + wait.min(RPM_RETRY_MAX));
                None
            }
        }
    }

    /// How often a frame that changes every ring goes out: two reports and their
    /// pauses for each ring of a port with fans.
    fn max_fps(&self) -> f32 {
        let ports = self.fans.iter().filter(|&&n| n > 0).count();
        let reports = 2 * self.model.rings().len() * ports.max(1);
        (1.0 / (reports as f32 * PACKET_GAP.as_secs_f32())).min(MAX_FPS)
    }

    /// The duty byte for `percent`: rounded, within the model's range (unknown
    /// means full speed).
    fn duty_byte(&self, percent: f32) -> u8 {
        if percent.is_nan() {
            return 100;
        }
        percent
            .round()
            .clamp(f32::from(self.model.min_duty()), 100.0) as u8
    }
}

impl<I: HidIo> Device for UniHub<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(self.max_fps())
            .with_note("Experimental: not yet tested on real hardware.")
            .with_note(
                "Set how many fans are on each port in LED layout: the hub cannot detect them. \
                 Ports set to 0 are left alone.",
            )
            .with_note(
                "Each update sends every changed ring of a fan port as its own USB report and \
                 waits 20 ms after each (as lian-li-linux does; the hub has no other flow \
                 control), so animations step a few times a second. When Candela stops, the \
                 hub keeps its last colours until it loses power; its own effects aren't used.",
            )
            .with_note(format!(
                "Red + green + blue of each LED is limited to {MAX_LED_LIMIT} (full white is \
                 765) to protect the hub."
            ))
            .with_note(format!(
                "Fan speed: each port with fans is a fan-control channel (Port 1 to 4). Nothing \
                 is sent to a port's speed until you choose a mode for it in Fan control; \
                 Candela never sends less than {} %.",
                self.model.min_duty()
            ))
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.sent.fill(None);
        self.count_sent = [None; GROUPS];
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
        let model = self.model;
        let per_fan = model.leds_per_fan();
        let mut rest = colors;
        for group in 0..GROUPS {
            let fans = self.fans[group];
            if fans == 0 {
                continue;
            }
            let (chain, tail) = rest.split_at(usize::from(fans) * per_fan);
            rest = tail;
            let mut start = 0;
            for (ring, &n) in model.rings().iter().enumerate() {
                // This ring of every fan, black for the fans the group doesn't chain.
                let mut leds: Vec<Rgb> = chain
                    .chunks(per_fan)
                    .flat_map(|fan| fan[start..start + n].iter().map(|&c| cap(c, MAX_LED_LIMIT)))
                    .collect();
                leds.resize(usize::from(model.max_fans()) * n, Rgb::BLACK);
                start += n;
                let port = model.led_port(group, ring);
                let report = protocol::colors(port, &leds);
                if self.sent[usize::from(port)].as_ref() == Some(&report) {
                    continue;
                }
                self.send_count(group, fans)?;
                self.sent[usize::from(port)] = None;
                self.link.send(Out::Output(&report))?;
                self.link
                    .send(Out::Feature(&protocol::static_effect(port)))?;
                self.sent[usize::from(port)] = Some(report);
            }
        }
        Ok(())
    }

    /// The hub never answers, so a report it dropped would stay dropped while the
    /// lighting stands still: the next frame sends every port's colours again.
    fn forget_shown(&mut self) {
        self.sent.fill(None);
    }

    fn options(&self) -> Vec<DeviceOption> {
        let all: u8 = self.fans.iter().sum();
        (0..GROUPS)
            .map(|p| {
                let room = MAX_FANS.saturating_sub(all - self.fans[p]);
                DeviceOption::number(
                    fans_key(p),
                    format!("Fans on port {}", p + 1),
                    FANS_HELP,
                    (0.0, f64::from(self.model.max_fans().min(room)), 1.0),
                    "fans",
                    f64::from(self.fans[p]),
                    f64::from(DEFAULT_FANS[p]),
                )
                .in_group(OPTION_GROUP_LAYOUT)
            })
            .collect()
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let port = (0..GROUPS)
            .find(|&p| fans_key(p) == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let option = self.options().swap_remove(port);
        // `check` clamps into the range, so the cast cannot wrap.
        let n = option.check(value)?.as_f64().unwrap_or_default().round() as u8;
        if n != self.fans[port] {
            self.fans[port] = n;
            for ring in 0..self.model.rings().len() {
                self.sent[usize::from(self.model.led_port(port, ring))] = None;
            }
            self.build_zones();
        }
        Ok(())
    }

    /// One channel per port with fans: each port has one PWM output and one
    /// tachometer, however many fans it chains.
    fn fan_channels(&self) -> Vec<FanChannel> {
        (0..GROUPS)
            .filter(|&p| self.fans[p] > 0)
            .map(|p| {
                // Opened, the hub takes a duty or the hand-back at once, and a release
                // sends nothing after it: the emergency service rescues a port with one
                // set (`the_emergency_service_rescues_ports_with_one_set`).
                FanChannel::fan(channel_id(p), format!("Port {}", p + 1), self.fans[p])
                    .with_min_duty(f32::from(self.model.min_duty()))
                    .rescued_by_one_set()
            })
            .collect()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let group = channel_group(channel)
            .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))?;
        let speed = match set {
            FanSet::Duty(d) => Speed::Duty(self.duty_byte(d)),
            FanSet::Hardware => Speed::Hardware,
            FanSet::Release => {
                // No more refreshes or speed reads for it; nothing is sent.
                self.speed[group] = Speed::Untouched;
                self.speed_sent[group] = None;
                return Ok(());
            }
        };
        let keepalive = matches!(speed, Speed::Duty(_))
            && self.speed_sent[group].is_none_or(|t| t.elapsed() >= SPEED_KEEPALIVE);
        if speed != self.speed[group] || keepalive {
            // Only noted once it went out, so a failed write is retried; and what was
            // noted before no longer counts: the hub may have got (part of) it.
            self.speed[group] = Speed::Untouched;
            self.send_speed(group, speed)?;
            self.speed[group] = speed;
            self.speed_sent[group] = Some(Instant::now());
        }
        Ok(())
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        // The hub is only asked while Candela drives at least one group.
        let engaged = self.speed.iter().any(|s| *s != Speed::Untouched);
        let rpm = if engaged { self.read_rpm() } else { None };
        (0..GROUPS)
            .filter(|&g| self.fans[g] > 0)
            .map(|g| {
                let duty = match self.speed[g] {
                    Speed::Duty(d) => Some(f32::from(d)),
                    Speed::Untouched | Speed::Hardware => None,
                };
                let rpm = rpm.and_then(|r| r[g]).map(u32::from);
                FanReading::new(channel_id(g), rpm, duty)
            })
            .collect()
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // Nothing to hand back: the hub keeps the last colours (see the module docs).
        self.sent.fill(None);
        Ok(())
    }
}

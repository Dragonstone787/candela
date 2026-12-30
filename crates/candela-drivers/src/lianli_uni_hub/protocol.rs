//! The hubs' reports and the allow-list in front of every write.
//!
//! Byte layouts are ported from lian-li-linux (Copyright (c) 2026 sgtaziz, MIT
//! licence, see the module docs of [`super`]), commit 09b7ffecc8:
//! `crates/lianli-devices/src/ene6k77/model.rs` (the models' fan counts, rings and
//! command variants) and `ene6k77/controller.rs` (fan quantity, colour reports,
//! effects, speed, motherboard PWM sync, the speed read), with the lengths it sends.
//! uni-sync (Copyright (c) 2023 Cameron Halter, MIT licence), commit 05f3946, sends
//! the same speed and PWM-sync bytes and gives the lowest duties (see
//! [`Model::min_duty`]). It writes them as output reports, where lian-li-linux, whose
//! README lists these hubs as tested, sends feature reports; Candela follows
//! lian-li-linux.
//!
//! Every report starts with report id `0xE0`. Commands are feature reports, colours
//! output reports.

use candela_core::Rgb;

pub(super) const REPORT_ID: u8 = 0xE0;
/// Fan groups ("ports") on every hub.
pub(super) const GROUPS: usize = 4;
/// The static effect's mode byte, the same on every ring of every model.
pub(super) const MODE_STATIC: u8 = 0x01;
/// The input report the speeds come back in, report id included.
pub(super) const INPUT_LEN: usize = 65;
/// Speeds above this are a stale or garbled reply, not a fan.
pub(super) const MAX_RPM: u16 = 6000;

/// The hubs this driver knows, by product id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Model {
    /// UNI HUB for UNI FAN SL (`a100`): one 16-LED ring port per group.
    Sl,
    /// UNI HUB for UNI FAN AL (`a101`): an 8-LED inner and a 12-LED outer ring port
    /// per group.
    Al,
    /// UNI HUB for UNI FAN SL V2 (`a103`): as the SL, up to six fans per group.
    SlV2,
    /// UNI HUB for UNI FAN AL V2 (`a104`): as the AL, up to six fans per group.
    AlV2,
}

impl Model {
    pub(super) fn from_pid(pid: u16) -> Option<Self> {
        match pid {
            0xA100 => Some(Model::Sl),
            0xA101 => Some(Model::Al),
            0xA103 => Some(Model::SlV2),
            0xA104 => Some(Model::AlV2),
            _ => None,
        }
    }

    fn v2(self) -> bool {
        matches!(self, Model::SlV2 | Model::AlV2)
    }

    /// Fans a group can chain.
    pub(super) fn max_fans(self) -> u8 {
        if self.v2() { 6 } else { 4 }
    }

    /// LEDs per fan on each LED port of a group, in port order: one 16-LED ring, or
    /// the inner 8 and the outer 12.
    pub(super) fn rings(self) -> &'static [usize] {
        match self {
            Model::Sl | Model::SlV2 => &[16],
            Model::Al | Model::AlV2 => &[8, 12],
        }
    }

    /// LEDs per fan.
    pub(super) fn leds_per_fan(self) -> usize {
        self.rings().iter().sum()
    }

    /// The LED port of ring `ring` of group `group`: `g` on the single-ring hubs,
    /// `2g` and `2g + 1` on the AL hubs.
    pub(super) fn led_port(self, group: usize, ring: usize) -> u8 {
        let rings = self.rings().len();
        (group * rings + ring) as u8
    }

    /// LED ports on the hub.
    fn led_ports(self) -> u8 {
        (GROUPS * self.rings().len()) as u8
    }

    /// LEDs a colour report for LED port `port` describes: every fan the group
    /// can chain, as lian-li-linux fills it.
    fn report_leds(self, port: u8) -> usize {
        let rings = self.rings();
        usize::from(self.max_fans()) * rings[usize::from(port) % rings.len()]
    }

    /// The motherboard PWM-sync sub-command (lian-li-linux and uni-sync agree).
    fn pwm_sync_command(self) -> u8 {
        match self {
            Model::Sl => 0x31,
            Model::Al => 0x42,
            Model::SlV2 | Model::AlV2 => 0x62,
        }
    }

    /// The lowest duty sent, percent. lian-li-linux sends any duty; uni-sync maps
    /// 0-100 % onto the fans' rated range, the duty byte being percent of the top
    /// speed: `(800 + 11 %) / 19` for SL and AL (800-1900 rpm, so 42-100) and
    /// `(250 + 17.5 %) / 20` for SL V2 and AL V2 (250-2000 rpm, so 12-100). Candela
    /// never goes below uni-sync's lowest byte.
    pub(super) fn min_duty(self) -> u8 {
        if self.v2() { 12 } else { 42 }
    }

    /// Where the four speeds start in the input report (report id at 0): the V2
    /// hubs put one byte before them.
    fn rpm_offset(self) -> usize {
        if self.v2() { 2 } else { 1 }
    }
}

/// `E0 10 …`: tells group `group` it chains `fans` fans. Each model words it its
/// own way (lian-li-linux `set_fan_quantity`).
pub(super) fn fan_count(model: Model, group: u8, fans: u8) -> [u8; 6] {
    match model {
        Model::Sl => [
            REPORT_ID,
            0x10,
            0x32,
            (group << 4) | (fans & 0x0F),
            0x00,
            0x00,
        ],
        Model::Al => [REPORT_ID, 0x10, 0x40, group + 1, fans, 0x00],
        Model::SlV2 => [
            REPORT_ID,
            0x10,
            0x60,
            (group << 4) | (fans & 0x0F),
            0x00,
            0x00,
        ],
        Model::AlV2 => [REPORT_ID, 0x10, 0x60, group + 1, fans, 0x00],
    }
}

/// `E0 30+p R B G …`: the colours of LED port `port`, blue before green, one triple
/// per LED, exactly as long as the LEDs (hidapi pads it to the report's size on
/// Windows, as lian-li-linux relies on).
pub(super) fn colors(port: u8, leds: &[Rgb]) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + leds.len() * 3);
    out.extend([REPORT_ID, 0x30 | port]);
    for c in leds {
        out.extend([c.r, c.b, c.g]);
    }
    out
}

/// `E0 10+p 01 00 00 00`: the static effect on LED port `port`, which shows its
/// colours: lian-li-linux's direct colours (static, normal speed byte `00`,
/// forward, full brightness `00`).
pub(super) fn static_effect(port: u8) -> [u8; 6] {
    [REPORT_ID, 0x10 | port, MODE_STATIC, 0x00, 0x00, 0x00]
}

/// `E0 10 sub mask 00 00`: group `group` follows the motherboard's PWM signal
/// (`on`) or the hub's duty; `mask = (1 << (4 + g)) | (on << g)`.
pub(super) fn pwm_sync(model: Model, group: u8, on: bool) -> [u8; 6] {
    let mask = (1u8 << (group + 4)) | (u8::from(on) << group);
    [REPORT_ID, 0x10, model.pwm_sync_command(), mask, 0x00, 0x00]
}

/// `E0 20+g 00 duty`: group `group`'s duty in percent, kept within the model's
/// range.
pub(super) fn speed(model: Model, group: u8, duty: u8) -> [u8; 4] {
    [
        REPORT_ID,
        0x20 | group,
        0x00,
        duty.clamp(model.min_duty(), 100),
    ]
}

/// `E0 50 00`: asks for the speeds, which then come as input report `E0`.
pub(super) fn rpm_request() -> [u8; 3] {
    [REPORT_ID, 0x50, 0x00]
}

/// The four groups' speeds from the input report (report id first), big-endian;
/// `None` for a value no fan turns at. `None` altogether for a short reply.
pub(super) fn parse_rpm(model: Model, report: &[u8]) -> Option<[Option<u16>; GROUPS]> {
    let at = model.rpm_offset();
    let bytes = report.get(at..at + 2 * GROUPS)?;
    let mut out = [None; GROUPS];
    for (g, slot) in out.iter_mut().enumerate() {
        let rpm = u16::from_be_bytes([bytes[2 * g], bytes[2 * g + 1]]);
        *slot = (rpm <= MAX_RPM).then_some(rpm);
    }
    Some(out)
}

/// A report on its way out.
#[derive(Clone, Copy, Debug)]
pub(super) enum Out<'a> {
    Feature(&'a [u8]),
    Output(&'a [u8]),
}

/// Why `bytes` may not go out.
fn refused(bytes: &[u8], why: &str) -> String {
    let head: Vec<String> = bytes.iter().take(6).map(|b| format!("{b:02X}")).collect();
    format!(
        "refused to send {} ({} bytes): {why}",
        head.join(" "),
        bytes.len()
    )
}

/// The allow-list: whether `out` is one of the reports this driver builds for
/// `model`, byte for byte. Checked right before the only write
/// ([`super::Link::send`]); everything else is refused, among it every hardware
/// effect but static, effect speed, direction and brightness other than lian-li-linux's
/// direct colours, the commit (`E0 60`), the motherboard ARGB sync, merging and
/// firmware requests.
pub(super) fn allowed(model: Model, out: Out<'_>) -> Result<(), String> {
    match out {
        Out::Output(b) => {
            let port = match *b {
                [REPORT_ID, cmd, ..]
                    if (cmd & 0xF0) == 0x30 && (cmd & 0x0F) < model.led_ports() =>
                {
                    cmd & 0x0F
                }
                _ => return Err(refused(b, "not a colour report of this hub")),
            };
            if b.len() != 2 + 3 * model.report_leds(port) {
                return Err(refused(b, "a colour report of the wrong length"));
            }
            Ok(())
        }
        Out::Feature(b) => {
            if b == rpm_request() {
                return Ok(());
            }
            if let [REPORT_ID, cmd, 0x00, duty] = *b
                && (cmd & 0xF0) == 0x20
                && usize::from(cmd & 0x0F) < GROUPS
                && (model.min_duty()..=100).contains(&duty)
            {
                return Ok(());
            }
            let Ok(six) = <[u8; 6]>::try_from(b) else {
                return Err(refused(b, "not a command of this driver"));
            };
            let port = six[1].wrapping_sub(0x10);
            if port < model.led_ports() && six == static_effect(port) {
                return Ok(());
            }
            for group in 0..GROUPS as u8 {
                if (0..=model.max_fans()).any(|n| six == fan_count(model, group, n))
                    || [false, true]
                        .iter()
                        .any(|&on| six == pwm_sync(model, group, on))
                {
                    return Ok(());
                }
            }
            Err(refused(b, "not a command of this driver"))
        }
    }
}

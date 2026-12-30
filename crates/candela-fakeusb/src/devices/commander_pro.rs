//! Corsair Commander Pro (`1b1c:0c10`): two LED channels, six fan headers, four
//! temperature probes, three voltage rails.
//!
//! From Candela's description `docs/protocols/corsair-lighting-node.md` (sections 2,
//! 5, 6, 10, 13) and research note `docs/research/corsair-commander-pro.md` (§1):
//! the ids, the report descriptor bytes (read from a real unit's sysfs, 27 bytes:
//! usage page 84, usage 52, a 16-byte input and a 63-byte output report), the
//! endpoints (OUT 02 with 64-byte packets, IN 81 with 16-byte packets, 1 ms), no
//! serial number, self-powered with 0 mA, `bcdDevice` 0.09, firmware 0.9.212,
//! bootloader 0.5, and every fan and sensor reply with its status codes.
//!
//! Fan speeds follow the duty last set with `23` (a header without a fixed duty runs
//! the stored curve, here a constant 40 %); the temperatures drift slowly. Both
//! models are this tool's own, see `docs/develop/fake-usb-devices.md`.

use super::lighting_node::{BAD_ARGUMENT, Identity, Lighting, OK, reply};
use super::{FakeDevice, HidSpec};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// The Commander Pro's report descriptor as research note §1.1 gives it.
const REPORT_DESCRIPTOR: [u8; 27] = [
    0x05, 0x84, 0x09, 0x52, 0xA1, 0x01, 0xA1, 0x00, 0x0A, 0x00, 0xFF, 0x75, 0x80, 0x95, 0x01, 0x81,
    0x02, 0xC0, 0x09, 0x1A, 0x75, 0x08, 0x95, 0x3F, 0x91, 0x02, 0xC0,
];

pub static SPEC: HidSpec = HidSpec {
    vid: 0x1B1C,
    pid: 0x0C10,
    bcd_device: 0x0009,
    manufacturer: "Corsair",
    product: "Commander PRO",
    serial: None,
    self_powered: true,
    max_power_ma: 0,
    in_ep: 0x81,
    in_packet: 16,
    out_ep: Some((0x02, 64)),
    interval: 1,
    report_descriptor: &REPORT_DESCRIPTOR,
    bulk: None,
};

pub const HEADERS: usize = 6;
pub const PROBES: usize = 4;

/// Status bytes of the fan and sensor commands (section 5).
const NO_PROBE: u8 = 0x11;
const NO_FIXED_DUTY: u8 = 0x12;
const BAD_FAN: u8 = 0x18;

/// What a header has, as `20` reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Header {
    Empty = 0,
    Dc = 1,
    Pwm = 2,
}

/// The fixed fan set-up of every fake: 4-pin fans on headers 1 and 2, a 3-pin fan
/// on header 3, nothing on 4 to 6; probes 1 and 2 connected (G8 and the liquidctl
/// example of the driver's tests have the same shape).
const LAYOUT: [Header; HEADERS] = [
    Header::Pwm,
    Header::Pwm,
    Header::Dc,
    Header::Empty,
    Header::Empty,
    Header::Empty,
];
const CONNECTED: [bool; PROBES] = [true, true, false, false];
/// Probe temperatures in hundredths of a degree, before the drift.
const BASE_TEMPS: [i16; PROBES] = [2691, 3425, 0, 0];
/// Full speed of the fake fans.
const MAX_RPM: [u16; 3] = [0, 1500, 2000];
/// Duty of the stored curve a header runs until it gets a fixed duty.
const CURVE_DUTY: u8 = 40;
/// How fast a fan follows a new duty (time constant).
const SPIN_UP: Duration = Duration::from_millis(800);
/// Voltages of the 12 V, 5 V and 3.3 V rails in millivolts.
const RAILS: [u16; 3] = [12_080, 5_020, 3_340];

#[derive(Clone, Debug)]
pub struct Fan {
    pub header: Header,
    /// The duty last set with `23`; `None` while it runs its stored curve.
    pub fixed_duty: Option<u8>,
    /// How many times `23` set it.
    pub duty_writes: u64,
    rpm: f64,
    at: Instant,
}

impl Fan {
    fn target(&self) -> f64 {
        let max = f64::from(MAX_RPM[self.header as usize]);
        max * f64::from(self.fixed_duty.unwrap_or(CURVE_DUTY).min(100)) / 100.0
    }

    /// Moves the speed towards the target up to `now`.
    fn advance(&mut self, now: Instant) {
        let dt = now.saturating_duration_since(self.at).as_secs_f64();
        let k = (-dt / SPIN_UP.as_secs_f64()).exp();
        self.rpm = self.target() + (self.rpm - self.target()) * k;
        self.at = now;
    }

    pub fn rpm(&self, now: Instant) -> u16 {
        let mut f = self.clone();
        f.advance(now);
        f.rpm.round() as u16
    }
}

pub struct CommanderPro {
    lighting: Lighting,
    pub fans: Vec<Fan>,
    started: Instant,
}

impl CommanderPro {
    pub fn new(index: usize) -> Self {
        Self::at(index, Instant::now())
    }

    fn at(index: usize, now: Instant) -> Self {
        let fans = LAYOUT
            .iter()
            .map(|&header| {
                let mut f = Fan {
                    header,
                    fixed_duty: None,
                    duty_writes: 0,
                    rpm: 0.0,
                    at: now,
                };
                // Running its curve since power-up.
                f.rpm = f.target();
                f
            })
            .collect();
        Self {
            lighting: Lighting::new(Identity {
                firmware: [0, 9, 212],
                bootloader: [0, 5],
                device_id: [0xFA, 0x4E, 0x10, index as u8],
                channels: 2,
            }),
            fans,
            started: now,
        }
    }

    /// A probe's temperature in hundredths of a degree: its base plus a slow drift
    /// of up to ±0.5 °C, and up to 3 °C more as the fans slow down.
    pub fn temperature(&self, probe: usize, now: Instant) -> i16 {
        let t = now.duration_since(self.started).as_secs_f64();
        let drift = 50.0 * (t / 30.0 + probe as f64).sin();
        let running: Vec<f64> = self
            .fans
            .iter()
            .filter(|f| f.header != Header::Empty)
            .map(|f| f64::from(f.fixed_duty.unwrap_or(CURVE_DUTY)))
            .collect();
        let duty = running.iter().sum::<f64>() / running.len().max(1) as f64;
        let warm = 300.0 * (1.0 - duty / 100.0);
        (f64::from(BASE_TEMPS[probe]) + drift + warm).round() as i16
    }

    /// The fan and sensor commands (sections 6 and 10).
    fn fan_command(&mut self, cmd: &[u8], now: Instant) -> Option<Vec<u8>> {
        let byte = |i: usize| cmd.get(i).copied().unwrap_or(0);
        let n = usize::from(byte(1));
        Some(match byte(0) {
            0x10 => reply(OK, &CONNECTED.map(u8::from)),
            0x11 if n >= PROBES => reply(BAD_ARGUMENT, &[]),
            0x11 if !CONNECTED[n] => reply(NO_PROBE, &[]),
            0x11 => reply(OK, &self.temperature(n, now).to_be_bytes()),
            0x12 if n >= RAILS.len() => reply(BAD_ARGUMENT, &[]),
            0x12 => reply(OK, &RAILS[n].to_be_bytes()),
            0x20 => reply(OK, &LAYOUT.map(|h| h as u8)),
            0x21 if n >= HEADERS => reply(BAD_ARGUMENT, &[]),
            0x21 => {
                let f = &mut self.fans[n];
                f.advance(now);
                let rpm = if f.header == Header::Empty {
                    0
                } else {
                    f.rpm.round() as u16
                };
                reply(OK, &rpm.to_be_bytes())
            }
            0x22 if n >= HEADERS => reply(BAD_FAN, &[]),
            0x22 => match self.fans[n].fixed_duty {
                Some(d) => reply(OK, &[d]),
                None => reply(NO_FIXED_DUTY, &[]),
            },
            0x23 if n >= HEADERS => reply(BAD_ARGUMENT, &[]),
            0x23 => {
                let f = &mut self.fans[n];
                f.advance(now);
                f.fixed_duty = Some(byte(2));
                f.duty_writes += 1;
                reply(OK, &[])
            }
            // Forbidden for Candela (section 11): answered, recorded.
            op @ 0x24..=0x29 => {
                let what = match op {
                    0x24 => "fan speed target",
                    0x25 => "fan curve",
                    0x26 => "external temperature",
                    0x27 => "force 3-pin mode",
                    0x28 => "header type",
                    _ => "read header type",
                };
                self.lighting.forbid(cmd, what, now);
                reply(OK, &[])
            }
            _ => return None,
        })
    }
}

impl FakeDevice for CommanderPro {
    fn spec(&self) -> &'static HidSpec {
        &SPEC
    }

    fn output_report(&mut self, data: &[u8], now: Instant) -> Vec<Vec<u8>> {
        let r = match self.lighting.handle(data, now) {
            Some(r) => r,
            None => match self.fan_command(data, now) {
                Some(r) => r,
                None => self.lighting.refuse(data, now),
            },
        };
        vec![r]
    }

    fn state(&self, now: Instant) -> Value {
        let fans: Vec<Value> = self
            .fans
            .iter()
            .enumerate()
            .map(|(i, f)| {
                json!({
                    "header": i,
                    "kind": match f.header { Header::Empty => "empty", Header::Dc => "3-pin", Header::Pwm => "4-pin" },
                    "fixed_duty": f.fixed_duty,
                    "duty_writes": f.duty_writes,
                    "rpm": if f.header == Header::Empty { 0 } else { f.rpm(now) },
                })
            })
            .collect();
        let probes: Vec<Value> = (0..PROBES)
            .map(|p| {
                json!({
                    "probe": p,
                    "connected": CONNECTED[p],
                    "celsius": CONNECTED[p].then(|| f64::from(self.temperature(p, now)) / 100.0),
                })
            })
            .collect();
        json!({ "lighting": self.lighting.state(now), "fans": fans, "probes": probes })
    }

    fn summary(&self, now: Instant) -> String {
        let mut s = self.lighting.summary(now);
        for (i, f) in self
            .fans
            .iter()
            .enumerate()
            .filter(|(_, f)| f.header != Header::Empty)
        {
            s += &format!(
                "  fan {} ({:?}): duty {}, {} rpm\n",
                i + 1,
                f.header,
                f.fixed_duty.map_or("curve".into(), |d| format!("{d} %")),
                f.rpm(now)
            );
        }
        for p in (0..PROBES).filter(|&p| CONNECTED[p]) {
            s += &format!(
                "  probe {}: {:.2} °C\n",
                p + 1,
                f64::from(self.temperature(p, now)) / 100.0
            );
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(d: &mut CommanderPro, bytes: &[u8], t: Instant) -> Vec<u8> {
        // As Windows delivers it: the 63-byte output report.
        let mut v = vec![0u8; 63];
        v[..bytes.len()].copy_from_slice(bytes);
        let mut r = d.output_report(&v, t);
        assert_eq!(r.len(), 1, "exactly one reply per command");
        assert_eq!(r[0].len(), 16);
        r.remove(0)
    }

    #[test]
    fn identity_and_layout() {
        let t = Instant::now();
        let mut d = CommanderPro::at(0, t);
        assert_eq!(
            &send(&mut d, &[0x02], t)[..4],
            &[0x00, 0x00, 0x09, 0xD4],
            "G1: 0.9.212"
        );
        assert_eq!(&send(&mut d, &[0x06], t)[..3], &[0x00, 0x00, 0x05]);
        // G8 shape: 4-pin, 4-pin, 3-pin, empty...
        assert_eq!(
            &send(&mut d, &[0x20], t)[..7],
            &[0x00, 0x02, 0x02, 0x01, 0x00, 0x00, 0x00]
        );
        assert_eq!(
            &send(&mut d, &[0x10], t)[..5],
            &[0x00, 0x01, 0x01, 0x00, 0x00]
        );
        assert_eq!(
            &send(&mut d, &[0x12, 0x00], t)[..3],
            &[0x00, 0x2F, 0x30],
            "12.08 V"
        );
        assert_eq!(send(&mut d, &[0x12, 0x03], t)[0], BAD_ARGUMENT);
    }

    #[test]
    fn temperatures() {
        let t = Instant::now();
        let mut d = CommanderPro::at(0, t);
        let r = send(&mut d, &[0x11, 0x00], t);
        assert_eq!(r[0], OK);
        let c = f64::from(i16::from_be_bytes([r[1], r[2]])) / 100.0;
        assert!((25.0..32.0).contains(&c), "{c}");
        assert_eq!(send(&mut d, &[0x11, 0x02], t)[0], NO_PROBE, "G9: no probe");
        assert_eq!(send(&mut d, &[0x11, 0x04], t)[0], BAD_ARGUMENT);
    }

    #[test]
    fn fans_follow_the_duty() {
        let t = Instant::now();
        let mut d = CommanderPro::at(0, t);
        let rpm = |r: Vec<u8>| u16::from_be_bytes([r[1], r[2]]);
        // Curve at 40 % of 2000 before anything is set.
        assert_eq!(rpm(send(&mut d, &[0x21, 0x00], t)), 800);
        assert_eq!(send(&mut d, &[0x22, 0x00], t)[0], NO_FIXED_DUTY);
        // G10-like: 75 % on header 1 (0-based 0).
        assert_eq!(send(&mut d, &[0x23, 0x00, 75], t), vec![0u8; 16]);
        assert_eq!(&send(&mut d, &[0x22, 0x00], t)[..2], &[0x00, 75]);
        let soon = rpm(send(&mut d, &[0x21, 0x00], t + Duration::from_millis(400)));
        assert!(soon > 800 && soon < 1500, "{soon}");
        let later = rpm(send(&mut d, &[0x21, 0x00], t + Duration::from_secs(10)));
        assert_eq!(later, 1500);
        // The 3-pin fan tops out at 1500, the empty header reads 0.
        send(&mut d, &[0x23, 0x02, 100], t);
        assert_eq!(
            rpm(send(&mut d, &[0x21, 0x02], t + Duration::from_secs(10))),
            1500
        );
        assert_eq!(rpm(send(&mut d, &[0x21, 0x04], t)), 0);
        assert_eq!(send(&mut d, &[0x21, 0x06], t)[0], BAD_ARGUMENT);
        assert_eq!(send(&mut d, &[0x22, 0x06], t)[0], BAD_FAN);
        let s = d.state(t + Duration::from_secs(10));
        assert_eq!(s["fans"][0]["fixed_duty"], 75);
        assert_eq!(s["fans"][0]["rpm"], 1500);
        assert_eq!(s["fans"][0]["duty_writes"], 1);
    }

    #[test]
    fn forbidden_fan_commands_are_recorded() {
        let t = Instant::now();
        let mut d = CommanderPro::at(0, t);
        assert_eq!(send(&mut d, &[0x25, 0x00, 0x00], t)[0], OK);
        assert_eq!(send(&mut d, &[0x28, 0x02, 0x00, 0x01], t)[0], OK);
        let s = d.state(t);
        assert_eq!(s["lighting"]["forbidden"][0]["what"], "fan curve");
        assert_eq!(s["lighting"]["forbidden"][1]["hex"], "28020001");
        assert_eq!(send(&mut d, &[0x7F], t)[0], 0x01);
    }

    #[test]
    fn lighting_works_as_on_the_lighting_node() {
        let t = Instant::now();
        let mut d = CommanderPro::at(0, t);
        send(&mut d, &[0x38, 0x01, 0x02], t);
        send(&mut d, &[0x32, 0x01, 0x05, 0x01, 0x00, 0x12], t);
        send(&mut d, &[0x32, 0x01, 0x05, 0x01, 0x01, 0x34], t);
        send(&mut d, &[0x32, 0x01, 0x05, 0x01, 0x02, 0x56], t);
        send(&mut d, &[0x33, 0xFF], t);
        assert_eq!(d.state(t)["lighting"]["channels"][1]["shown"][5], "#123456");
    }
}

//! Wire format of the Lian Li UNI HUB SL-INF (an ENE 6K77 controller).
//!
//! Every report starts with report id `0xE0`. Colours are a 353-byte output report;
//! every other command (fan count, effect, frame latch, fan speed) is a 7-byte
//! **feature** report, as FanControl.LianLi sends them, tested end to end on an
//! SL-INF hub ("the colour output report followed by the effect feature report");
//! lian-li-linux sends the same. The hub never answers them.
//!
//! Why it matters: on Windows hidapi pads every output report to the longest one the
//! interface declares, here 353 bytes, so a 6-byte command sent as an output report
//! (as OpenRGB does) costs as much as a colour report: about 6 ms over the hub's
//! full-speed interrupt endpoint (64 bytes per 1-ms frame). A feature report is a
//! short control transfer, about a millisecond.
//!
//! Fan speed: the group's duty `E0 20+g 00 duty` (10-100 %), the motherboard PWM
//! sync register `E0 10 62 mask` with `mask = 1 << (4 + g) | on << g` (one group per
//! write), and the speed request `E0 50 00`, after which the hub answers a
//! GET_REPORT for input report `E0` (65 bytes) with the four groups' speeds,
//! big-endian, from byte 1.
//!
//! Sources: OpenRGB (GPL, behaviour only), lian-li-linux (MIT) and FanControl.LianLi
//! (MIT; "verified end to end" on an SL-INF hub), which agree on the lighting bytes.
//! The fan bytes are from FanControl.LianLi and lian-li-linux, and match a capture
//! of L-Connect (`e0 20 00 2f 00 00 00`).

use candela_core::Rgb;

/// Report id at the start of every report.
pub(super) const REPORT_ID: u8 = 0xE0;
/// Bytes in a colour report: report id, command, then up to 117 LEDs.
pub(super) const COLOR_LEN: usize = 353;
/// Header bytes of a colour report.
const COLOR_HEADER: usize = 2;

const CMD_CONFIG: u8 = 0x10;
const SUB_FAN_COUNT: u8 = 0x60;
const SUB_PASSTHROUGH: u8 = 0x61;
const CMD_EFFECT: u8 = 0x10;
const CMD_COLORS: u8 = 0x30;

/// Static colours from the colour report.
pub(super) const MODE_STATIC: u8 = 0x01;
/// The hub's rainbow wave; ignores the colour report.
pub(super) const MODE_RAINBOW: u8 = 0x05;
/// Slowest effect speed (OpenRGB uses it for static colours). Speeds run
/// `02, 01, 00, FF, FE` from slowest to fastest.
pub(super) const SPEED_SLOWEST: u8 = 0x02;
/// Medium effect speed.
pub(super) const SPEED_NORMAL: u8 = 0x00;
/// Default effect direction.
pub(super) const DIRECTION_FORWARD: u8 = 0x00;
/// Brightness bytes: `00` is 100 %, `01` 75 %, `02` 50 %, `03` 25 %, `08` off.
pub(super) const BRIGHTNESS_FULL: u8 = 0x00;
/// 75 % brightness.
pub(super) const BRIGHTNESS_75: u8 = 0x01;

/// A colour report.
pub(super) type ColorReport = [u8; COLOR_LEN];

/// `[E0 10 60 g+1 n 00]`: `fans` fans are chained on group `group` (0-based).
pub(super) fn fan_count(group: u8, fans: u8) -> Feature {
    feature(&[CMD_CONFIG, SUB_FAN_COUNT, group + 1, fans, 0x00])
}

/// `[E0 10+p mode speed direction brightness]`: the effect of LED port `port`. With
/// [`MODE_STATIC`] this shows the port's colour report.
pub(super) fn effect(port: u8, mode: u8, speed: u8, direction: u8, brightness: u8) -> Feature {
    feature(&[CMD_EFFECT + port, mode, speed, direction, brightness])
}

/// `[E0 30+p R B G …]`: the colours of LED port `port`, from [`payload`], zero padded.
pub(super) fn colors(port: u8, payload: &[u8]) -> ColorReport {
    let mut r = [0u8; COLOR_LEN];
    r[0] = REPORT_ID;
    r[1] = CMD_COLORS + port;
    let n = payload.len().min(COLOR_LEN - COLOR_HEADER);
    r[COLOR_HEADER..COLOR_HEADER + n].copy_from_slice(&payload[..n]);
    r
}

/// Bytes in a feature report, report id included (L-Connect's size).
pub(super) const FEATURE_LEN: usize = 7;
/// Bytes in the speed (input) report, report id included.
pub(super) const INPUT_LEN: usize = 65;
/// The lowest duty the hub takes while running: L-Connect sends `max(10, percent)`,
/// and the firmware runs SL-INF fans at about 210 rpm there rather than stopping.
pub(super) const MIN_DUTY: u8 = 10;
/// Speeds above this are not believed: after a hibernate the hub returns an idle
/// buffer that decodes to about 50000 rpm (FanControl.LianLi).
pub(super) const MAX_RPM: u16 = 6000;

const CMD_SPEED: u8 = 0x20;
const SUB_PWM_SYNC: u8 = 0x62;
const CMD_READ: u8 = 0x50;
const SUB_RPM: u8 = 0x00;

/// A feature report.
pub(super) type Feature = [u8; FEATURE_LEN];

fn feature(bytes: &[u8]) -> Feature {
    let mut f = [0u8; FEATURE_LEN];
    f[0] = REPORT_ID;
    f[1..=bytes.len()].copy_from_slice(bytes);
    f
}

/// `[E0 20+g 00 duty]`: runs group `group` (0-based) at `duty` percent, raised to
/// [`MIN_DUTY`] and capped at 100.
pub(super) fn speed(group: u8, duty: u8) -> Feature {
    feature(&[CMD_SPEED + group, 0x00, duty.clamp(MIN_DUTY, 100)])
}

/// `[E0 10 62 mask]`: group `group` follows the motherboard's PWM signal (`on`) or
/// the host's duty (off). The high nibble selects the group, the low one sets it.
pub(super) fn pwm_sync(group: u8, on: bool) -> Feature {
    let mask = (1u8 << (4 + group)) | (u8::from(on) << group);
    feature(&[CMD_CONFIG, SUB_PWM_SYNC, mask])
}

/// `[E0 10 61 00]`: motherboard ARGB passthrough off, so the hub shows what the
/// host sends. While it is on, the hub shows the motherboard's ARGB signal and
/// ignores lighting commands; L-Connect writes its saved switch at its start and
/// after every resume, and other tools turn it on at their start (description,
/// section 11). Never sent with passthrough on.
pub(super) fn passthrough_off() -> Feature {
    feature(&[CMD_CONFIG, SUB_PASSTHROUGH, 0x00])
}

/// `[E0 60 00 01]`: shows the effects just set on every LED port together, as
/// L-Connect and lian-li-linux do after setting the hub's own effects. The hub keeps
/// nothing over a power cycle, so this writes no flash (FanControl.LianLi).
pub(super) fn frame_latch() -> Feature {
    feature(&[0x60, 0x00, 0x01])
}

/// `[E0 50 00]`: asks for the groups' speeds, read back as input report `E0`.
pub(super) fn rpm_request() -> Feature {
    feature(&[CMD_READ, SUB_RPM])
}

/// The four groups' speeds from the input report read after [`rpm_request`]
/// (report id first). `None` for a report that isn't one, and per group for a speed
/// above [`MAX_RPM`].
pub(super) fn parse_rpm(report: &[u8]) -> Option<[Option<u16>; 4]> {
    if report.len() < 9 || report[0] != REPORT_ID {
        return None;
    }
    Some(std::array::from_fn(|g| {
        let rpm = u16::from_be_bytes([report[1 + 2 * g], report[2 + 2 * g]]);
        (rpm <= MAX_RPM).then_some(rpm)
    }))
}

/// Caps `c` so that `r + g + b <= max_sum`, scaling its channels down together
/// (rounding down, so the cap always holds).
pub(crate) fn cap(c: Rgb, max_sum: u16) -> Rgb {
    let sum = u32::from(c.channel_sum());
    let max = u32::from(max_sum);
    if sum <= max {
        return c;
    }
    let scale = |v: u8| (u32::from(v) * max / sum) as u8;
    Rgb::new(scale(c.r), scale(c.g), scale(c.b))
}

/// The colour-report bytes for one ring: red, blue, green per LED (the hub's
/// order), each LED capped with [`cap`].
pub(super) fn payload(leds: &[Rgb], max_sum: u16) -> Vec<u8> {
    leds.iter()
        .flat_map(|&c| {
            let c = cap(c, max_sum);
            [c.r, c.b, c.g]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(bytes: &[u8]) -> Vec<u8> {
        let mut v = vec![0u8; FEATURE_LEN];
        v[..bytes.len()].copy_from_slice(bytes);
        v
    }

    #[test]
    fn commands_are_7_byte_features() {
        assert_eq!(
            fan_count(0, 3).to_vec(),
            report(&[0xE0, 0x10, 0x60, 0x01, 0x03, 0x00])
        );
        assert_eq!(
            fan_count(3, 4).to_vec(),
            report(&[0xE0, 0x10, 0x60, 0x04, 0x04])
        );
        assert_eq!(
            effect(
                5,
                MODE_STATIC,
                SPEED_SLOWEST,
                DIRECTION_FORWARD,
                BRIGHTNESS_FULL
            )
            .to_vec(),
            report(&[0xE0, 0x15, 0x01, 0x02, 0x00, 0x00])
        );
        assert_eq!(
            effect(
                0,
                MODE_RAINBOW,
                SPEED_NORMAL,
                DIRECTION_FORWARD,
                BRIGHTNESS_75
            )
            .to_vec(),
            report(&[0xE0, 0x10, 0x05, 0x00, 0x00, 0x01])
        );
    }

    #[test]
    fn fan_reports_are_7_byte_features() {
        // L-Connect's own write, from a capture: group 1 at 47 %.
        assert_eq!(speed(0, 47), [0xE0, 0x20, 0x00, 0x2F, 0x00, 0x00, 0x00]);
        assert_eq!(speed(3, 100), [0xE0, 0x23, 0x00, 0x64, 0x00, 0x00, 0x00]);
        // Never below the 10 % the firmware runs at, never above 100 %.
        assert_eq!(speed(1, 0), [0xE0, 0x21, 0x00, 0x0A, 0x00, 0x00, 0x00]);
        assert_eq!(speed(2, 200)[3], 100);
        // Motherboard PWM sync: g0 off = 10, g0 on = 11, g3 on = 88.
        assert_eq!(pwm_sync(0, false), [0xE0, 0x10, 0x62, 0x10, 0x00, 0x00, 0x00]);
        assert_eq!(pwm_sync(0, true), [0xE0, 0x10, 0x62, 0x11, 0x00, 0x00, 0x00]);
        assert_eq!(pwm_sync(1, false)[3], 0x20);
        assert_eq!(pwm_sync(2, true)[3], 0x44);
        assert_eq!(pwm_sync(3, true), [0xE0, 0x10, 0x62, 0x88, 0x00, 0x00, 0x00]);
        assert_eq!(rpm_request(), [0xE0, 0x50, 0x00, 0x00, 0x00, 0x00, 0x00]);
    }

    #[test]
    fn speeds_are_four_big_endian_words() {
        let mut report = vec![0u8; INPUT_LEN];
        report[0] = 0xE0;
        report[1..9].copy_from_slice(&[0x04, 0x9C, 0x00, 0xD2, 0x00, 0x00, 0xC3, 0x50]);
        // 1180 rpm, 210 rpm, nothing attached, and 50000 (the post-hibernate idle buffer).
        assert_eq!(parse_rpm(&report), Some([Some(1180), Some(210), Some(0), None]));
        assert_eq!(parse_rpm(&report[..8]), None, "too short");
        report[0] = 0x01;
        assert_eq!(parse_rpm(&report), None, "another report");
    }

    #[test]
    fn colour_report_is_rbg_and_padded() {
        let bytes = payload(&[Rgb::new(1, 2, 3), Rgb::new(4, 5, 6)], 765);
        assert_eq!(bytes, [1, 3, 2, 4, 6, 5]);
        let r = colors(7, &bytes);
        assert_eq!(r.len(), 353);
        assert_eq!(&r[..8], &[0xE0, 0x37, 1, 3, 2, 4, 6, 5]);
        assert!(r[8..].iter().all(|&b| b == 0));
        // An empty payload blanks the port.
        assert!(colors(0, &[]).iter().skip(2).all(|&b| b == 0));
        // Never more than the report holds.
        let long = vec![9u8; 400];
        let r = colors(1, &long);
        assert!(r[2..].iter().all(|&b| b == 9));
    }

    #[test]
    fn each_led_is_capped() {
        assert_eq!(cap(Rgb::new(100, 200, 160), 460), Rgb::new(100, 200, 160));
        let white = cap(Rgb::WHITE, 460);
        assert_eq!(white, Rgb::new(153, 153, 153));
        assert!(white.channel_sum() <= 460);
        let yellow = cap(Rgb::new(255, 255, 0), 460);
        assert_eq!(yellow, Rgb::new(230, 230, 0));
        assert_eq!(cap(Rgb::WHITE, 120), Rgb::new(40, 40, 40));
        for r in (0..=255u8).step_by(15) {
            for g in (0..=255u8).step_by(15) {
                for b in (0..=255u8).step_by(15) {
                    for max in [120u16, 300, 460] {
                        let c = cap(Rgb::new(r, g, b), max);
                        assert!(c.channel_sum() <= max);
                        assert!(c.r <= r && c.g <= g && c.b <= b);
                    }
                }
            }
        }
        assert_eq!(payload(&[Rgb::WHITE], 460), [153, 153, 153]);
    }
}

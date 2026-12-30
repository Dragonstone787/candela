//! Wire format of the Corsair Lighting Node family.
//!
//! Every command is one 64-byte output report, written as 65 bytes with the
//! unnumbered report id `0x00` in front. The controller answers each command with a
//! 16-byte input report whose first byte is a status (`0x00` = ok).
//!
//! Learned from the behaviour of OpenRGB, liquidctl, OpenLinkHub and SignalRGB; no
//! code was copied. Frames, begin and the pacing follow the protocol description
//! `docs/protocols/corsair-lighting-node.md` (7.2, 7.3).
//!
//! Only the commands in [`ALLOWED`] can be built here; everything its section 11
//! forbids (stored effects, brightness, port type, LED count and detection, the
//! device id, firmware and header-type commands) has no constructor. [`Gate`] checks
//! every packet right before it is written: its whole form, and that the fan
//! commands go only to a device whose own id is a Commander Pro's.

use candela_core::Rgb;

/// Bytes in one output report, including the leading report id.
pub(super) const PACKET_LEN: usize = 65;
/// LEDs per direct-colour packet. Every reference uses 50 (5 header bytes + 50 of
/// data fit in the 64-byte report).
pub(super) const CHUNK: usize = 50;

const CMD_FIRMWARE: u8 = 0x02;
const CMD_PROBES: u8 = 0x10;
const CMD_TEMPERATURE: u8 = 0x11;
const CMD_FAN_MODES: u8 = 0x20;
const CMD_FAN_SPEED: u8 = 0x21;
const CMD_FAN_RUNNING: u8 = 0x22;
const CMD_FAN_DUTY: u8 = 0x23;
const CMD_DIRECT: u8 = 0x32;
const CMD_COMMIT: u8 = 0x33;
const CMD_BEGIN: u8 = 0x34;
const CMD_PORT_STATE: u8 = 0x38;

/// Every command byte this module builds: the firmware request, the Commander Pro's
/// probe, temperature, header, speed and duty reads and its fixed duty, colours,
/// commit, begin and port state. Nothing else can go out.
pub(super) const ALLOWED: [u8; 11] = [
    CMD_FIRMWARE,
    CMD_PROBES,
    CMD_TEMPERATURE,
    CMD_FAN_MODES,
    CMD_FAN_SPEED,
    CMD_FAN_RUNNING,
    CMD_FAN_DUTY,
    CMD_DIRECT,
    CMD_COMMIT,
    CMD_BEGIN,
    CMD_PORT_STATE,
];

/// The Commander Pro's commands: its fan headers and probes. Only for a device
/// whose own product id is a Commander Pro's (14.3, question 11).
const FAN_COMMANDS: [u8; 6] = [
    CMD_PROBES,
    CMD_TEMPERATURE,
    CMD_FAN_MODES,
    CMD_FAN_SPEED,
    CMD_FAN_RUNNING,
    CMD_FAN_DUTY,
];

/// Byte 0 of every output report: the device has no numbered reports.
const REPORT_ID: u8 = 0x00;
/// Offset of the colour bytes in a direct packet.
const DIRECT_DATA: usize = 6;

/// One output report, report id included.
pub(super) type Packet = [u8; PACKET_LEN];

/// Who drives a channel's LEDs (command `0x38`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PortState {
    /// The controller's own stored effect.
    Hardware = 0x01,
    /// Colours streamed by the host.
    Software = 0x02,
}

/// The colour plane carried by one direct packet: the controller takes a chunk's
/// red, green and blue values in three separate packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Plane {
    Red = 0,
    Green = 1,
    Blue = 2,
}

impl Plane {
    /// All planes in the order the references send them.
    pub(super) const ALL: [Plane; 3] = [Plane::Red, Plane::Green, Plane::Blue];

    /// This plane's component of `c`.
    pub(super) fn of(self, c: Rgb) -> u8 {
        match self {
            Plane::Red => c.r,
            Plane::Green => c.g,
            Plane::Blue => c.b,
        }
    }
}

/// A zero-padded output report holding `command`, one of [`ALLOWED`].
fn packet(command: &[u8]) -> Packet {
    debug_assert!(ALLOWED.contains(&command[0]), "command {:02x} is not allowed", command[0]);
    let mut p = [0u8; PACKET_LEN];
    p[0] = REPORT_ID;
    p[1..=command.len()].copy_from_slice(command);
    p
}

/// `[02]`: asks for the firmware version (see [`parse_firmware`]).
pub(super) fn firmware_request() -> Packet {
    packet(&[CMD_FIRMWARE])
}

/// `[38 ch state]`: hands a channel to the host or back to the controller.
pub(super) fn port_state(channel: u8, state: PortState) -> Packet {
    packet(&[CMD_PORT_STATE, channel, state as u8])
}

/// `[33 FF]`: shows the colours written since the last commit, on all channels.
/// It also counts as activity for the controller's 20-second watchdog.
pub(super) fn commit() -> Packet {
    packet(&[CMD_COMMIT, 0xFF])
}

/// `[34 ch]`: begin, which iCUE sends once after taking a channel (7.2). Not
/// stored; what it does on genuine units isn't documented (the Corsair Lighting
/// Protocol's imitation clears the channel's colours, which the frame then sets).
pub(super) fn begin(channel: u8) -> Packet {
    packet(&[CMD_BEGIN, channel])
}

/// `[32 ch start count plane values…]`: one plane of up to [`CHUNK`] LEDs starting
/// at LED `start`.
///
/// Callers keep `start + colors.len()` within a channel's 204 LEDs, so both fit a byte.
pub(super) fn direct(channel: u8, start: usize, plane: Plane, colors: &[Rgb]) -> Packet {
    debug_assert!(colors.len() <= CHUNK && start + colors.len() <= usize::from(u8::MAX));
    let mut p = packet(&[
        CMD_DIRECT,
        channel,
        start as u8,
        colors.len() as u8,
        plane as u8,
    ]);
    for (byte, c) in p[DIRECT_DATA..].iter_mut().zip(colors) {
        *byte = plane.of(*c);
    }
    p
}

/// The Commander PRO's fan headers and probes (research note
/// `corsair-commander-pro.md` §1). Only these are ever sent: reads of the probes,
/// temperatures, header kinds and speeds, and a fixed duty. Never the header kind
/// (`28`, stored), curves or rpm targets (`24`–`26`), or anything else.
pub(super) mod fans {
    use super::{CMD_FAN_DUTY, CMD_FAN_MODES, CMD_FAN_RUNNING, CMD_FAN_SPEED, CMD_PROBES, CMD_TEMPERATURE, Packet, packet};

    /// Fan headers and temperature probes.
    pub(in super::super) const HEADERS: usize = 6;
    pub(in super::super) const PROBES: usize = 4;
    /// A fan's lowest duty, and that of a header the user marked as a pump's (Open
    /// Link Hub's value, 14.3 question 9).
    pub(in super::super) const LOWEST: u8 = 20;
    pub(in super::super) const PUMP_LOWEST: u8 = 50;

    /// What a header is, as `20` reports it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in super::super) enum Header {
        Empty,
        /// A 3-pin fan, run by voltage.
        Dc,
        /// A 4-pin fan, run by PWM.
        Pwm,
        /// Still finding out after power-up (`03`).
        Detecting,
    }

    impl Header {
        pub(in super::super) fn has_fan(self) -> bool {
            matches!(self, Header::Dc | Header::Pwm)
        }
    }

    /// `[20]`: what each header has.
    pub(in super::super) fn modes_request() -> Packet {
        packet(&[CMD_FAN_MODES])
    }

    /// `00 m0 … m5`: `01` 3-pin, `02` 4-pin, `03` detecting, `00` nothing (or off).
    pub(in super::super) fn parse_modes(reply: &[u8]) -> Option<[Header; HEADERS]> {
        let [0x00, rest @ ..] = reply else { return None };
        let m = rest.get(..HEADERS)?;
        Some(std::array::from_fn(|i| match m[i] {
            0x01 => Header::Dc,
            0x02 => Header::Pwm,
            0x03 => Header::Detecting,
            _ => Header::Empty,
        }))
    }

    /// `[10]`: which probes are connected.
    pub(in super::super) fn probes_request() -> Packet {
        packet(&[CMD_PROBES])
    }

    /// `00 p0 … p3`: `01` connected.
    pub(in super::super) fn parse_probes(reply: &[u8]) -> Option<[bool; PROBES]> {
        let [0x00, rest @ ..] = reply else { return None };
        let p = rest.get(..PROBES)?;
        Some(std::array::from_fn(|i| p[i] == 0x01))
    }

    /// `[11 probe]`: a probe's temperature.
    pub(in super::super) fn temperature_request(probe: u8) -> Packet {
        packet(&[CMD_TEMPERATURE, probe])
    }

    /// `00 hi lo`: signed hundredths of a degree.
    pub(in super::super) fn parse_temperature(reply: &[u8]) -> Option<f64> {
        match reply {
            [0x00, hi, lo, ..] => Some(f64::from(i16::from_be_bytes([*hi, *lo])) / 100.0),
            _ => None,
        }
    }

    /// `[21 header]`: a header's speed.
    pub(in super::super) fn speed_request(header: u8) -> Packet {
        packet(&[CMD_FAN_SPEED, header])
    }

    /// `00 hi lo`: rpm.
    pub(in super::super) fn parse_speed(reply: &[u8]) -> Option<u16> {
        match reply {
            [0x00, hi, lo, ..] => Some(u16::from_be_bytes([*hi, *lo])),
            _ => None,
        }
    }

    /// `[23 header duty]`: runs a header at a fixed duty, 0–100 % (callers keep the
    /// floor). It replaces the header's curve or speed target; the controller keeps
    /// it while it has SATA power.
    pub(in super::super) fn duty(header: u8, percent: u8) -> Packet {
        packet(&[CMD_FAN_DUTY, header, percent.min(100)])
    }

    /// What runs on a header, as `22` tells it (section 10, 14.3 question 12).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in super::super) enum Running {
        /// A fixed duty (`23`), in percent.
        Duty(u8),
        /// The controller's own curve or a speed target (status `12`): a `23` would
        /// replace it.
        OwnControl,
    }

    /// `[22 header]`: what runs on a header. A read; nothing in Candela sends it yet
    /// (the emergency service will, 14.3 question 12).
    pub(in super::super) fn running_request(header: u8) -> Packet {
        packet(&[CMD_FAN_RUNNING, header])
    }

    /// `00 d` while a fixed duty runs, status `12` otherwise.
    pub(in super::super) fn parse_running(reply: &[u8]) -> Option<Running> {
        match reply {
            [0x00, d, ..] if *d <= 100 => Some(Running::Duty(*d)),
            [0x12, ..] => Some(Running::OwnControl),
            _ => None,
        }
    }
}

/// The allow-list, asked right before every write: the whole form of each command
/// this module builds, the values that change held to their range.
#[derive(Clone, Copy, Debug)]
pub(super) struct Gate {
    /// The device's own product id is a Commander Pro's (`0c10`, `1d00`): only then
    /// may fan commands go out (14.3, question 11). A device rule can open another
    /// id as a Commander Pro.
    pub(super) fans: bool,
    /// Headers the user marked as a pump's: their duty never goes below
    /// [`fans::PUMP_LOWEST`].
    pub(super) pump: [bool; fans::HEADERS],
}

impl Gate {
    pub(super) fn new(fans: bool) -> Self {
        Self { fans, pump: [false; fans::HEADERS] }
    }

    /// Lets `p` through, or says why not.
    pub(super) fn check(&self, p: &Packet) -> Result<(), String> {
        let no = |why: &str| Err(format!("{why}: {:02X?}", &p[..8]));
        if p[0] != REPORT_ID {
            return no("not an unnumbered report");
        }
        let m = &p[1..];
        let channel = m[1] <= 1;
        // Where the command must have ended.
        let end = match m[0] {
            CMD_FIRMWARE => 1,
            CMD_PORT_STATE if channel && matches!(m[2], 0x01 | 0x02) => 3,
            CMD_COMMIT if m[1] == 0xFF => 2,
            CMD_BEGIN if channel => 2,
            CMD_DIRECT
                if channel
                    && (1..=CHUNK as u8).contains(&m[3])
                    && m[4] <= Plane::Blue as u8
                    && usize::from(m[2]) + usize::from(m[3]) <= usize::from(u8::MAX) =>
            {
                5 + usize::from(m[3])
            }
            c if FAN_COMMANDS.contains(&c) && !self.fans => {
                return no("a fan command for a device whose own id isn't a Commander Pro's");
            }
            CMD_PROBES | CMD_FAN_MODES => 1,
            CMD_TEMPERATURE if usize::from(m[1]) < fans::PROBES => 2,
            CMD_FAN_SPEED | CMD_FAN_RUNNING if usize::from(m[1]) < fans::HEADERS => 2,
            CMD_FAN_DUTY if usize::from(m[1]) < fans::HEADERS => {
                let lowest = if self.pump[usize::from(m[1])] { fans::PUMP_LOWEST } else { fans::LOWEST };
                if !(lowest..=100).contains(&m[2]) {
                    return no("not a duty this header may get");
                }
                3
            }
            _ => return no("not a command this driver sends"),
        };
        if m[end..].iter().any(|&b| b != 0) {
            return no("bytes after the end of the command");
        }
        Ok(())
    }
}

/// The firmware version in a reply to [`firmware_request`]: status `0x00`, then
/// major, minor and patch in bytes 1 to 3.
pub(super) fn parse_firmware(reply: &[u8]) -> Option<String> {
    match reply {
        [0x00, major, minor, patch, ..] => Some(format!("{major}.{minor}.{patch}")),
        _ => None,
    }
}

/// Appends the direct packets of a whole channel: for each block of up to
/// [`CHUNK`] LEDs, its red, green and blue planes, as every program sends them (7.3).
/// No port-state or commit packet is added.
pub(super) fn encode_channel(channel: u8, colors: &[Rgb], out: &mut Vec<Packet>) {
    for (i, chunk) in colors.chunks(CHUNK).enumerate() {
        for plane in Plane::ALL {
            out.push(direct(channel, i * CHUNK, plane, chunk));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 65-byte report holding `bytes` after the report id.
    fn report(bytes: &[u8]) -> Vec<u8> {
        let mut v = vec![0u8; PACKET_LEN];
        v[1..=bytes.len()].copy_from_slice(bytes);
        v
    }

    #[test]
    fn command_packets_are_zero_padded_65_byte_reports() {
        assert_eq!(firmware_request().to_vec(), report(&[0x02]));
        assert_eq!(
            port_state(1, PortState::Software).to_vec(),
            report(&[0x38, 0x01, 0x02])
        );
        assert_eq!(
            port_state(0, PortState::Hardware).to_vec(),
            report(&[0x38, 0x00, 0x01])
        );
        assert_eq!(commit().to_vec(), report(&[0x33, 0xFF]));
    }

    #[test]
    fn direct_packet_carries_one_plane() {
        let colors = [Rgb::new(1, 2, 3), Rgb::new(4, 5, 6), Rgb::new(7, 8, 9)];
        assert_eq!(
            direct(1, 50, Plane::Red, &colors).to_vec(),
            report(&[0x32, 0x01, 50, 3, 0x00, 1, 4, 7])
        );
        assert_eq!(
            direct(1, 50, Plane::Green, &colors).to_vec(),
            report(&[0x32, 0x01, 50, 3, 0x01, 2, 5, 8])
        );
        assert_eq!(
            direct(0, 200, Plane::Blue, &colors).to_vec(),
            report(&[0x32, 0x00, 200, 3, 0x02, 3, 6, 9])
        );
        // A full chunk exactly fills the report.
        let full = direct(0, 0, Plane::Red, &[Rgb::new(9, 0, 0); CHUNK]);
        assert_eq!(&full[..DIRECT_DATA], &[0, 0x32, 0, 0, 50, 0]);
        assert!(
            full[DIRECT_DATA..DIRECT_DATA + CHUNK]
                .iter()
                .all(|&b| b == 9)
        );
        assert!(full[DIRECT_DATA + CHUNK..].iter().all(|&b| b == 0));
    }

    #[test]
    fn firmware_reply_is_major_minor_patch() {
        // A Lighting Node Pro reply as recorded in liquidctl's tests.
        let reply = [0x00, 0x00, 0x09, 0xd4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(parse_firmware(&reply).as_deref(), Some("0.9.212"));
        assert_eq!(parse_firmware(&[0x01, 0, 9, 212]), None, "error status");
        assert_eq!(parse_firmware(&[0x00, 1]), None, "too short");
    }

    #[test]
    fn a_channel_goes_out_whole_block_by_block() {
        let next = vec![Rgb::new(1, 2, 3); 120];
        let mut out = Vec::new();
        encode_channel(0, &next, &mut out);
        // 120 LEDs = blocks of 50, 50 and 20, red, green and blue each.
        let heads: Vec<[u8; 4]> = out.iter().map(|p| [p[3], p[4], p[5], p[6]]).collect();
        assert_eq!(
            heads,
            vec![
                [0, 50, 0, 1],
                [0, 50, 1, 2],
                [0, 50, 2, 3],
                [50, 50, 0, 1],
                [50, 50, 1, 2],
                [50, 50, 2, 3],
                [100, 20, 0, 1],
                [100, 20, 1, 2],
                [100, 20, 2, 3],
            ]
        );
    }

    /// The description's golden packets G1, G4, G5, G6 and G7, byte for byte.
    #[test]
    fn golden_packets() {
        // G1: the firmware request; the Lighting Node Core's reply is 0.9.16.
        assert_eq!(firmware_request().to_vec(), report(&[0x02]));
        let mut reply = [0u8; 16];
        reply[1..4].copy_from_slice(&[0x00, 0x09, 0x10]);
        assert_eq!(parse_firmware(&reply).as_deref(), Some("0.9.16"));
        // G4: take channel 0.
        assert_eq!(port_state(0, PortState::Software).to_vec(), report(&[0x38, 0x00, 0x02]));
        // G5: LEDs 0 to 2 of channel 0 red, then the commit.
        let red = [Rgb::new(0xFF, 0, 0); 3];
        let mut out = Vec::new();
        encode_channel(0, &red, &mut out);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].to_vec(), report(&[0x32, 0x00, 0x00, 0x03, 0x00, 0xFF, 0xFF, 0xFF]));
        assert_eq!(out[1].to_vec(), report(&[0x32, 0x00, 0x00, 0x03, 0x01]));
        assert_eq!(out[2].to_vec(), report(&[0x32, 0x00, 0x00, 0x03, 0x02]));
        assert_eq!(commit().to_vec(), report(&[0x33, 0xFF]));
        // G6: the second block of a 96-LED channel, red plane: LEDs 50 to 95.
        let mut out = Vec::new();
        encode_channel(0, &[Rgb::new(7, 8, 9); 96], &mut out);
        assert_eq!(&out[3][1..6], &[0x32, 0x00, 0x32, 0x2E, 0x00]);
        assert!(out[3][6..6 + 46].iter().all(|&b| b == 7));
        assert!(out[3][6 + 46..].iter().all(|&b| b == 0));
        // G7: hand channel 1 back.
        assert_eq!(port_state(1, PortState::Hardware).to_vec(), report(&[0x38, 0x01, 0x01]));
        // Begin, as iCUE sends it after taking channel 1.
        assert_eq!(begin(1).to_vec(), report(&[0x34, 0x01]));
    }

    /// Section 11: nothing outside the allow-list can be built. Every constructor's
    /// command byte is in [`ALLOWED`], and no forbidden byte is.
    #[test]
    fn only_allowed_commands_can_be_built() {
        use super::fans::*;
        let built = [
            firmware_request(),
            port_state(0, PortState::Software),
            port_state(1, PortState::Hardware),
            commit(),
            begin(0),
            direct(0, 0, Plane::Red, &[Rgb::WHITE]),
            modes_request(),
            probes_request(),
            temperature_request(0),
            speed_request(0),
            running_request(0),
            duty(0, 50),
        ];
        let gate = Gate::new(true);
        for p in &built {
            assert!(ALLOWED.contains(&p[1]), "{:02x}", p[1]);
            assert_eq!(gate.check(p), Ok(()), "{:02x}", p[1]);
        }
        // `22` is allowed since the third check (14.3, question 12): a read.
        let forbidden = [
            0x01, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x12, 0x24, 0x25, 0x26, 0x27, 0x28,
            0x29, 0x30, 0x35, 0x36, 0x37, 0x39, 0x3A, 0x3B, 0x3C, 0x3D,
        ];
        for f in forbidden {
            assert!(!ALLOWED.contains(&f), "{f:02x} must not be sendable");
        }
    }

    #[test]
    fn commander_pro_fan_packets_and_replies() {
        use super::fans::*;
        assert_eq!(&duty(2, 75)[..4], &[0x00, 0x23, 0x02, 0x4B]);
        assert_eq!(duty(0, 140)[3], 100);
        assert_eq!(&speed_request(5)[..3], &[0x00, 0x21, 0x05]);
        assert_eq!(&temperature_request(1)[..3], &[0x00, 0x11, 0x01]);
        // liquidctl #813: headers 1-3 4-pin, 4-6 empty; probes 1 and 2.
        let modes = parse_modes(&[0x00, 0x02, 0x02, 0x02, 0x00, 0x00, 0x00]).unwrap();
        assert_eq!(modes.iter().filter(|h| h.has_fan()).count(), 3);
        assert_eq!(parse_modes(&[0x00, 0x03, 0x01, 0, 0, 0, 0]).unwrap()[..2], [Header::Detecting, Header::Dc]);
        assert_eq!(parse_probes(&[0x00, 0x01, 0x01, 0x00, 0x00]).unwrap(), [true, true, false, false]);
        // liquidctl's fixtures: 26.91 °C, 940 rpm; a bad status is no reading.
        assert_eq!(parse_temperature(&[0x00, 0x0A, 0x83]), Some(26.91));
        assert_eq!(parse_temperature(&[0x00, 0xFF, 0x38]), Some(-2.0));
        assert_eq!(parse_speed(&[0x00, 0x03, 0xAC]), Some(940));
        assert_eq!(parse_speed(&[0x11, 0x03, 0xAC]), None);
        assert!(parse_modes(&[0x00, 0x02]).is_none());
    }

    #[test]
    fn what_runs_on_a_header_is_read_with_22() {
        use super::fans::*;
        assert_eq!(running_request(5).to_vec(), report(&[0x22, 0x05]));
        // A fixed duty of 40 %, and the controller's own curve or a speed target.
        assert_eq!(parse_running(&[0x00, 0x28, 0, 0]), Some(Running::Duty(40)));
        assert_eq!(parse_running(&[0x12, 0, 0, 0]), Some(Running::OwnControl));
        assert_eq!(parse_running(&[0x00, 0xC8]), None, "not a percentage");
        assert_eq!(parse_running(&[0x18, 0x28]), None, "a header number of 6 or more");
        assert_eq!(parse_running(&[]), None);
    }

    /// The gate: every packet the driver builds passes, and nothing else, among
    /// it everything section 11 forbids.
    #[test]
    fn the_gate_lets_only_the_described_forms_through() {
        use super::fans::*;
        let gate = Gate::new(true);
        let ok = |bytes: &[u8]| gate.check(&raw(bytes)).is_ok();
        assert!(ok(&[0x38, 0x01, 0x01]) && ok(&[0x33, 0xFF]) && ok(&[0x34, 0x00]) && ok(&[0x02]));
        assert!(ok(&[0x32, 0x00, 0x00, 0x03, 0x02, 9, 9, 9]));
        for (bytes, why) in [
            (&[0x38, 0x02, 0x02][..], "a third channel"),
            (&[0x38, 0x00, 0x03], "another port state"),
            (&[0x38, 0x00, 0x02, 0x01], "a byte too many"),
            (&[0x33, 0x00], "a commit of another kind"),
            (&[0x32, 0x00, 0x00, 0x00, 0x00], "no LEDs"),
            (&[0x32, 0x00, 0x00, 0x33, 0x00], "51 LEDs"),
            (&[0x32, 0x00, 0x00, 0x02, 0x03], "a fourth plane"),
            (&[0x32, 0x00, 0xFE, 0x02, 0x00], "past LED 255"),
            (&[0x32, 0x00, 0x00, 0x01, 0x00, 1, 1], "colours past the count"),
            (&[0x02, 0x01], "a firmware request with more"),
            (&[0x11, 0x04], "a fifth probe"),
            (&[0x21, 0x06], "a seventh header"),
            (&[0x22, 0x06], "a seventh header"),
            (&[0x23, 0x06, 50], "a seventh header"),
            (&[0x23, 0x00, 19], "below a fan's lowest duty"),
            (&[0x23, 0x00, 101], "above 100 %"),
            (&[0x23, 0x00, 50, 1], "a byte too many"),
            (&[0x20, 0x01], "a header read with more"),
            (&[0x28, 0x02, 0x00, 0x00], "the stored header type"),
            (&[0x24, 0x00, 0x03, 0xE8], "a speed target"),
            (&[0x25, 0x00, 0x00], "a curve"),
            (&[0x26, 0x00, 0x0A, 0x00], "an outside temperature"),
            (&[0x27, 0x01], "3-pin mode"),
            (&[0x04, 1, 2, 3, 4], "the device id"),
            (&[0x05], "the firmware update"),
            (&[0x35, 0x00], "a stored effect"),
            (&[0x37, 0x00], "the effect reset"),
            (&[0x39, 0x00, 0x64], "brightness"),
            (&[0x3B, 0x00, 0x01], "the port type"),
            (&[0x3C, 0x00], "the LED detection"),
        ] {
            assert!(!ok(bytes), "{why}: {bytes:02X?}");
        }
        let mut numbered = raw(&[0x02]);
        numbered[0] = 0x01;
        assert!(gate.check(&numbered).is_err());
        // Of every command byte, only those of the allow-list can pass at all.
        for c in 0..=255u8 {
            let passes = ok(&[c]) || (0..=255u8).any(|b| ok(&[c, b]) || [1, 2, 50].iter().any(|&x| ok(&[c, b, x])));
            assert_eq!(passes, ALLOWED.contains(&c) && c != 0x32, "{c:02x}");
        }
        // A pump's header: 50 % at least.
        let mut pump = Gate::new(true);
        pump.pump[2] = true;
        assert!(pump.check(&duty(2, 49)).is_err() && pump.check(&duty(2, 50)).is_ok());
        assert!(pump.check(&duty(1, 20)).is_ok());
    }

    /// 14.3 question 11: another id opened as a Commander Pro gets its lighting, and
    /// none of the fan commands, reads included.
    #[test]
    fn fan_commands_go_only_to_a_commander_pros_own_id() {
        use super::fans::*;
        let gate = Gate::new(false);
        for p in [modes_request(), probes_request(), temperature_request(0), speed_request(0), running_request(0), duty(0, 50)] {
            assert!(gate.check(&p).is_err(), "{:02x}", p[1]);
        }
        for p in [firmware_request(), port_state(0, PortState::Software), commit(), begin(0)] {
            assert!(gate.check(&p).is_ok(), "{:02x}", p[1]);
        }
    }

    /// A packet of `bytes`, built around the constructors.
    fn raw(bytes: &[u8]) -> Packet {
        let mut p = [0u8; PACKET_LEN];
        p[1..=bytes.len()].copy_from_slice(bytes);
        p
    }
}

//! The WireView Pro II USB serial protocol.
//!
//! Written from the device's documented behaviour as observed by the
//! wireview-linux and wireview-hwmon projects (no code taken from them):
//!
//! - The device is an STM32 USB CDC ACM port (VID 0483, PID 5740: ST's generic
//!   virtual COM port id, so other gadgets may share it).
//! - Raising RTS makes it send a NUL-terminated welcome string starting with
//!   `"Thermal Grizzly WireView"`; that identifies it before anything is sent.
//! - Commands are one byte; each answer is a fixed-size little-endian struct
//!   with no framing or checksum.
//! - Vendor data (3 bytes: vendor `0xEF`, product, firmware version) tells the
//!   models apart: product 5 is the WireView Pro II, 6 the Noctua Edition (same
//!   protocol); 7 and 8 are the WireView II family with a different frame.
//! - The sensor frame is 100 bytes (layout in [`decode_frame`]).

use crate::util::reading;
use candela_core::{SensorKind, SensorReading};

/// ST's virtual COM port ids, used by the WireView firmware (to find its port on
/// Linux and Windows).
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub(crate) const USB_VID: u16 = 0x0483;
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub(crate) const USB_PID: u16 = 0x5740;
/// Every WireView welcome string starts like this.
pub(crate) const WELCOME_PREFIX: &[u8] = b"Thermal Grizzly WireView";
/// Longest welcome string accepted.
pub(crate) const WELCOME_MAX: usize = 64;
/// Line settings (a CDC ACM device ignores the baud rate, but set the usual one).
pub(crate) const BAUD: u32 = 115_200;

pub(crate) const CMD_READ_VENDOR_DATA: u8 = 0x01;
pub(crate) const CMD_READ_UID: u8 = 0x02;
pub(crate) const CMD_READ_SENSOR_VALUES: u8 = 0x04;

pub(crate) const VENDOR_DATA_LEN: usize = 3;
pub(crate) const UID_LEN: usize = 12;
pub(crate) const FRAME_LEN: usize = 100;

const VENDOR_THERMAL_GRIZZLY: u8 = 0xEF;

/// A supported model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Model {
    ProII,
    ProIINoctua,
}

impl Model {
    /// Product name, used as the readings' hardware.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Model::ProII => "WireView Pro II",
            Model::ProIINoctua => "WireView Pro II Noctua Edition",
        }
    }
}

/// Whether vendor data comes from a Thermal Grizzly device with a known product
/// number: what a WireView that didn't greet must answer to count as one.
pub(crate) fn is_thermal_grizzly(vendor_data: &[u8; VENDOR_DATA_LEN]) -> bool {
    vendor_data[0] == VENDOR_THERMAL_GRIZZLY && (5..=8).contains(&vendor_data[1])
}

/// Identifies the model from the vendor data, or explains why it is not supported.
pub(crate) fn identify(vendor_data: &[u8; VENDOR_DATA_LEN]) -> Result<Model, String> {
    match (vendor_data[0], vendor_data[1]) {
        (VENDOR_THERMAL_GRIZZLY, 5) => Ok(Model::ProII),
        (VENDOR_THERMAL_GRIZZLY, 6) => Ok(Model::ProIINoctua),
        (VENDOR_THERMAL_GRIZZLY, p @ (7 | 8)) => Err(format!(
            "a WireView II (product {p}) is connected; its sensor data format differs from the Pro II and is not supported yet"
        )),
        (v, p) => Err(format!("unknown WireView product {v:02X}{p:02X}")),
    }
}

/// Whether bytes received after raising RTS contain the welcome string.
pub(crate) fn is_welcome(bytes: &[u8]) -> bool {
    bytes
        .windows(WELCOME_PREFIX.len())
        .any(|w| w == WELCOME_PREFIX)
}

/// The USB serial number the firmware derives from the chip's 96-bit unique id
/// (STM32 USB library: 8 hex digits of word0 + word2, then the top 4 hex digits
/// of word1). It is what `/dev/serial/by-id` shows and identifies the device.
pub(crate) fn usb_serial_from_uid(uid: &[u8; UID_LEN]) -> String {
    let word =
        |i: usize| u32::from_le_bytes([uid[i * 4], uid[i * 4 + 1], uid[i * 4 + 2], uid[i * 4 + 3]]);
    format!("{:08X}{:04X}", word(0).wrapping_add(word(2)), word(1) >> 16)
}

/// One of the six 12V pins.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Pin {
    pub millivolts: i16,
    pub milliamps: u32,
}

/// One decoded sensor frame.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Frame {
    /// Onboard in, onboard out, external 1, external 2; 0.1 °C.
    pub temps_decidegrees: [i16; 4],
    /// The device's own supply voltage, mV.
    pub vdd_mv: u16,
    /// Fan duty, percent.
    pub fan_duty: u8,
    pub pins: [Pin; 6],
    /// Firmware's total current, mA.
    pub total_current_ma: u32,
    /// Firmware's average pin voltage, mV.
    pub avg_voltage_mv: u16,
    /// PSU capability from the sense pins: 0 = 600 W, 1 = 450 W, 2 = 300 W, 3 = 150 W.
    pub psu_cap: u8,
    /// Active faults, bit per fault (see [`FAULTS`]).
    pub fault_status: u16,
    /// Faults seen since they were last cleared.
    pub fault_log: u16,
}

/// Fault bits of [`Frame::fault_status`] and [`Frame::fault_log`].
pub(crate) const FAULTS: [&str; 6] = [
    "chip over-temperature",
    "thermistor over-temperature",
    "over-current",
    "wire over-current",
    "over-power",
    "current imbalance",
];

/// Why a received frame was thrown away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameError {
    Length(usize),
    /// Padding bytes are always zero in real frames: this one is misaligned.
    Padding,
    FanDuty(u8),
    /// Values no 12V-2x6 connector can show (garbage from a desynchronised read).
    Implausible,
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FrameError::Length(n) => write!(f, "sensor frame has {n} bytes instead of {FRAME_LEN}"),
            FrameError::Padding => write!(f, "corrupt sensor frame (padding not zero)"),
            FrameError::FanDuty(d) => write!(f, "corrupt sensor frame (fan duty {d} %)"),
            FrameError::Implausible => write!(f, "corrupt sensor frame (impossible values)"),
        }
    }
}

fn u16_at(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn i16_at(b: &[u8], off: usize) -> i16 {
    i16::from_le_bytes([b[off], b[off + 1]])
}

fn u32_at(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

/// Decodes and checks a 100-byte sensor frame. Layout (little-endian, 4-byte
/// aligned C struct):
///
/// | offset | field |
/// |---|---|
/// | 0  | 4 × i16 temperatures, 0.1 °C |
/// | 8  | u16 Vdd, mV |
/// | 10 | u8 fan duty, % |
/// | 11 | padding |
/// | 12 | 6 × pin: i16 mV, 2 padding, u32 mA, u32 mW (12 bytes each) |
/// | 84 | u32 total power, mW |
/// | 88 | u32 total current, mA |
/// | 92 | u16 average voltage, mV |
/// | 94 | u8 PSU capability |
/// | 95 | padding |
/// | 96 | u16 fault status |
/// | 98 | u16 fault log |
pub(crate) fn decode_frame(b: &[u8]) -> Result<Frame, FrameError> {
    if b.len() != FRAME_LEN {
        return Err(FrameError::Length(b.len()));
    }
    if b[11] != 0 || b[95] != 0 {
        return Err(FrameError::Padding);
    }
    if b[10] > 100 {
        return Err(FrameError::FanDuty(b[10]));
    }
    let mut f = Frame {
        vdd_mv: u16_at(b, 8),
        fan_duty: b[10],
        total_current_ma: u32_at(b, 88),
        avg_voltage_mv: u16_at(b, 92),
        psu_cap: b[94],
        fault_status: u16_at(b, 96),
        fault_log: u16_at(b, 98),
        ..Frame::default()
    };
    for (i, t) in f.temps_decidegrees.iter_mut().enumerate() {
        *t = i16_at(b, i * 2);
    }
    for (i, pin) in f.pins.iter_mut().enumerate() {
        let off = 12 + i * 12;
        *pin = Pin {
            millivolts: i16_at(b, off),
            milliamps: u32_at(b, off + 4),
        };
    }
    // A 12V pin between -1 V and 20 V carrying at most 60 A (rated 9.5 A), and a
    // supply rail under 6 V: anything else is a misaligned read.
    let pins_ok = f
        .pins
        .iter()
        .all(|p| (-1000..=20_000).contains(&p.millivolts) && p.milliamps <= 60_000);
    if !pins_ok || f.vdd_mv > 6000 {
        return Err(FrameError::Implausible);
    }
    Ok(f)
}

/// PSU capability in watts for the sense-pin code.
fn psu_cap_watts(code: u8) -> Option<f64> {
    match code {
        0 => Some(600.0),
        1 => Some(450.0),
        2 => Some(300.0),
        3 => Some(150.0),
        _ => None,
    }
}

/// Temperature probes report out-of-range values when nothing is connected.
fn temperature(decidegrees: i16) -> Option<f64> {
    (-400..=2000)
        .contains(&decidegrees)
        .then(|| f64::from(decidegrees) / 10.0)
}

/// Turns a frame into readings with ids `<prefix>/...` and the given hardware name.
pub(crate) fn frame_readings(f: &Frame, prefix: &str, hardware: &str) -> Vec<SensorReading> {
    use SensorKind as K;
    let mut out = Vec::with_capacity(32);
    let mut push = |id: &str, kind: K, label: &str, value: f64, unit: &str| {
        out.push(reading(
            format!("{prefix}/{id}"),
            hardware,
            kind,
            label,
            value,
            unit,
        ));
    };
    let mut total_w = 0.0;
    let mut total_a = 0.0;
    for (i, pin) in f.pins.iter().enumerate() {
        let n = i + 1;
        let v = f64::from(pin.millivolts) / 1000.0;
        let a = f64::from(pin.milliamps) / 1000.0;
        total_w += v * a;
        total_a += a;
        push(
            &format!("pin{n}_voltage"),
            K::Voltage,
            &format!("12V pin {n} voltage"),
            v,
            "V",
        );
        push(
            &format!("pin{n}_current"),
            K::Current,
            &format!("12V pin {n} current"),
            a,
            "A",
        );
        push(
            &format!("pin{n}_power"),
            K::Power,
            &format!("12V pin {n} power"),
            v * a,
            "W",
        );
    }
    push("power", K::Power, "Total power", total_w, "W");
    push("current", K::Current, "Total current", total_a, "A");
    push(
        "voltage",
        K::Voltage,
        "Average voltage",
        f64::from(f.avg_voltage_mv) / 1000.0,
        "V",
    );
    let temps = [
        ("temp_in", "Onboard temperature (in)"),
        ("temp_out", "Onboard temperature (out)"),
        ("temp_ext1", "External temperature 1"),
        ("temp_ext2", "External temperature 2"),
    ];
    for ((id, label), raw) in temps.iter().zip(f.temps_decidegrees) {
        if let Some(t) = temperature(raw) {
            push(id, K::Temperature, label, t, "°C");
        }
    }
    push(
        "vdd",
        K::Voltage,
        "Supply voltage (Vdd)",
        f64::from(f.vdd_mv) / 1000.0,
        "V",
    );
    push("fan_duty", K::Load, "Fan duty", f64::from(f.fan_duty), "%");
    if let Some(w) = psu_cap_watts(f.psu_cap) {
        push("psu_cap", K::Power, "PSU capability (sense pins)", w, "W");
    }
    push(
        "fault_status",
        K::Other,
        "Active faults (bit mask)",
        f64::from(f.fault_status),
        "",
    );
    push(
        "fault_log",
        K::Other,
        "Fault log (bit mask)",
        f64::from(f.fault_log),
        "",
    );
    out
}

/// Names of the faults set in a fault bit mask.
pub(crate) fn fault_names(mask: u16) -> Vec<&'static str> {
    FAULTS
        .iter()
        .enumerate()
        .filter(|(bit, _)| mask & (1 << bit) != 0)
        .map(|(_, name)| *name)
        .collect()
}

/// Encodes a frame the way the device sends it (for tests and the simulator).
#[cfg(test)]
pub(crate) fn encode_frame(f: &Frame) -> [u8; FRAME_LEN] {
    let mut b = [0u8; FRAME_LEN];
    for (i, t) in f.temps_decidegrees.iter().enumerate() {
        b[i * 2..i * 2 + 2].copy_from_slice(&t.to_le_bytes());
    }
    b[8..10].copy_from_slice(&f.vdd_mv.to_le_bytes());
    b[10] = f.fan_duty;
    let mut total_mw = 0u32;
    for (i, p) in f.pins.iter().enumerate() {
        let off = 12 + i * 12;
        let mw = (i64::from(p.millivolts) * i64::from(p.milliamps) / 1000).max(0) as u32;
        total_mw += mw;
        b[off..off + 2].copy_from_slice(&p.millivolts.to_le_bytes());
        b[off + 4..off + 8].copy_from_slice(&p.milliamps.to_le_bytes());
        b[off + 8..off + 12].copy_from_slice(&mw.to_le_bytes());
    }
    b[84..88].copy_from_slice(&total_mw.to_le_bytes());
    b[88..92].copy_from_slice(&f.total_current_ma.to_le_bytes());
    b[92..94].copy_from_slice(&f.avg_voltage_mv.to_le_bytes());
    b[94] = f.psu_cap;
    b[96..98].copy_from_slice(&f.fault_status.to_le_bytes());
    b[98..100].copy_from_slice(&f.fault_log.to_le_bytes());
    b
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A frame as a WireView Pro II on an RTX 5090 under load might send it.
    pub(crate) fn loaded_frame() -> Frame {
        let pins = [
            (12_050, 8_120),
            (12_046, 7_980),
            (12_041, 9_310),
            (12_048, 8_050),
            (12_052, 7_640),
            (12_044, 8_400),
        ];
        Frame {
            temps_decidegrees: [452, 487, -32768, 386],
            vdd_mv: 3_302,
            fan_duty: 45,
            pins: pins.map(|(mv, ma)| Pin {
                millivolts: mv,
                milliamps: ma,
            }),
            total_current_ma: 49_500,
            avg_voltage_mv: 12_047,
            psu_cap: 0,
            fault_status: 0,
            fault_log: 0b10_0000,
        }
    }

    #[test]
    fn round_trips_a_frame() {
        let f = loaded_frame();
        let bytes = encode_frame(&f);
        assert_eq!(decode_frame(&bytes), Ok(f));
    }

    /// A frame written out by hand, byte by byte, as captured from the wire.
    #[test]
    fn decodes_constructed_bytes() {
        #[rustfmt::skip]
        let bytes: [u8; FRAME_LEN] = [
            0xC4, 0x01, 0xE7, 0x01, 0x00, 0x80, 0x82, 0x01, // temps 45.2, 48.7, none, 38.6 °C
            0xE6, 0x0C, 0x2D, 0x00,                         // Vdd 3302 mV, fan 45 %, pad
            0x12, 0x2F, 0x00, 0x00, 0xB8, 0x1F, 0x00, 0x00, 0x36, 0x7E, 0x01, 0x00, // pin 1: 12050 mV, 8120 mA, 97846 mW
            0x0E, 0x2F, 0x00, 0x00, 0x2C, 0x1F, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // pin 2: 12046 mV, 7980 mA
            0x09, 0x2F, 0x00, 0x00, 0x5E, 0x24, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // pin 3: 12041 mV, 9310 mA
            0x10, 0x2F, 0x00, 0x00, 0x72, 0x1F, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // pin 4: 12048 mV, 8050 mA
            0x14, 0x2F, 0x00, 0x00, 0xD8, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // pin 5: 12052 mV, 7640 mA
            0x0C, 0x2F, 0x00, 0x00, 0xD0, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // pin 6: 12044 mV, 8400 mA
            0x00, 0x00, 0x00, 0x00,                         // total power (unused)
            0x5C, 0xC1, 0x00, 0x00,                         // total current 49500 mA
            0x0F, 0x2F, 0x00, 0x00,                         // avg 12047 mV, PSU cap 600 W, pad
            0x00, 0x00, 0x20, 0x00,                         // faults: none active, imbalance logged
        ];
        let f = decode_frame(&bytes).unwrap();
        assert_eq!(f.pins, loaded_frame().pins);
        assert_eq!(f.temps_decidegrees, [452, 487, -32768, 386]);
        assert_eq!((f.vdd_mv, f.fan_duty, f.psu_cap), (3302, 45, 0));
        assert_eq!((f.total_current_ma, f.avg_voltage_mv), (49_500, 12_047));
        assert_eq!((f.fault_status, f.fault_log), (0, 0x20));
        assert_eq!(fault_names(f.fault_log), ["current imbalance"]);
    }

    #[test]
    fn rejects_corrupt_frames() {
        let good = encode_frame(&loaded_frame());
        assert_eq!(decode_frame(&good[..99]), Err(FrameError::Length(99)));
        let mut b = good;
        b[11] = 0x7A;
        assert_eq!(decode_frame(&b), Err(FrameError::Padding));
        let mut b = good;
        b[95] = 1;
        assert_eq!(decode_frame(&b), Err(FrameError::Padding));
        let mut b = good;
        b[10] = 105;
        assert_eq!(decode_frame(&b), Err(FrameError::FanDuty(105)));
        let mut b = good;
        b[16..20].copy_from_slice(&70_000u32.to_le_bytes()); // 70 A on pin 1
        assert_eq!(decode_frame(&b), Err(FrameError::Implausible));
        let mut b = good;
        b[12..14].copy_from_slice(&25_000i16.to_le_bytes()); // 25 V
        assert_eq!(decode_frame(&b), Err(FrameError::Implausible));
        // The welcome string read as a frame: shifted, garbage everywhere.
        let mut shifted = [0u8; FRAME_LEN];
        shifted[..32].copy_from_slice(b"Thermal Grizzly WireView Pro II\0");
        assert!(decode_frame(&shifted).is_err());
    }

    #[test]
    fn maps_a_frame_to_readings() {
        let r = frame_readings(&loaded_frame(), "wireview/20A1B2C3D4E5", "WireView Pro II");
        let get = |id: &str| {
            r.iter()
                .find(|x| x.id == format!("wireview/20A1B2C3D4E5/{id}"))
                .unwrap_or_else(|| panic!("no {id}"))
        };
        let pin3 = get("pin3_current");
        assert_eq!(pin3.label, "12V pin 3 current");
        assert_eq!(
            (pin3.kind, pin3.unit.as_str(), pin3.value),
            (SensorKind::Current, "A", 9.31)
        );
        assert_eq!(get("pin1_voltage").value, 12.05);
        assert!((get("pin1_power").value - 12.05 * 8.12).abs() < 1e-9);
        let total = get("power");
        let expected: f64 = loaded_frame()
            .pins
            .iter()
            .map(|p| f64::from(p.millivolts) / 1000.0 * f64::from(p.milliamps) / 1000.0)
            .sum();
        assert!((total.value - expected).abs() < 1e-9);
        assert!((596.0..597.0).contains(&total.value), "{}", total.value);
        assert!((get("current").value - 49.5).abs() < 1e-9);
        assert_eq!(get("voltage").value, 12.047);
        assert_eq!(get("temp_in").value, 45.2);
        assert_eq!(get("temp_out").label, "Onboard temperature (out)");
        assert_eq!(get("temp_ext2").value, 38.6);
        assert!(
            !r.iter().any(|x| x.id.ends_with("temp_ext1")),
            "unconnected probe"
        );
        assert_eq!(get("psu_cap").value, 600.0);
        assert_eq!(get("fan_duty").value, 45.0);
        assert_eq!(get("vdd").value, 3.302);
        assert_eq!(get("fault_log").value, 32.0);
        assert!(r.iter().all(|x| x.hardware == "WireView Pro II"));
    }

    #[test]
    fn identifies_models() {
        assert_eq!(identify(&[0xEF, 5, 4]), Ok(Model::ProII));
        assert_eq!(identify(&[0xEF, 6, 4]), Ok(Model::ProIINoctua));
        assert!(identify(&[0xEF, 7, 1]).unwrap_err().contains("WireView II"));
        assert!(identify(&[0x12, 0x34, 1]).unwrap_err().contains("1234"));
    }

    #[test]
    fn recognizes_welcome_strings() {
        assert!(is_welcome(b"Thermal Grizzly WireView Pro II"));
        assert!(is_welcome(b"\x00\xffThermal Grizzly WireView II"));
        assert!(!is_welcome(b"Marlin 2.1"));
        assert!(!is_welcome(b""));
    }

    #[test]
    fn derives_the_usb_serial() {
        // Made up: word0 = 0x00010002, word1 = 0x5E6F0304, word2 = 0x1A2A3C4B
        let uid = [
            0x02, 0x00, 0x01, 0x00, 0x04, 0x03, 0x6F, 0x5E, 0x4B, 0x3C, 0x2A, 0x1A,
        ];
        assert_eq!(usb_serial_from_uid(&uid), "1A2B3C4D5E6F");
    }
}

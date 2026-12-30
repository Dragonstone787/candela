//! The messages of section 6, built as they are written through hidapi: the
//! report id first (10), or 00 for the forms without one (A-SE and T, section 3).
//! Pure functions of the values, so the golden packets of section 13 can test them
//! byte for byte. Values arrive already whole and within their ranges (section 8);
//! the builders keep them there anyway.

use super::models::{REPORT_ID, TEXT_MAX};

/// Every message but T's is 64 bytes on the wire (section 3).
pub const LEN: usize = 64;
/// The start marker and constant of the framed messages (4.4).
pub const START: u8 = 0x68;
pub const FRAME_CONSTANT: u8 = 0x01;
/// Their command byte: show the payload (4.4).
pub const SHOW: u8 = 0x01;
/// Their end marker (4.4).
pub const END: u8 = 0x16;

/// What a digit display's mode byte says its digits are (4.1 to 4.3).
pub mod mode {
    /// A temperature, °C sign lit.
    pub const CELSIUS: u8 = 0x13;
    /// A temperature, °F sign lit.
    pub const FAHRENHEIT: u8 = 0x23;
    /// A load in percent; on the LS SE a power in watts.
    pub const LOAD: u8 = 0x4C;
}

/// The unit every temperature of a message is in (Candela converts, 4.11).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TempUnit {
    #[default]
    Celsius,
    Fahrenheit,
}

impl TempUnit {
    /// The unit byte of the framed messages (4.4).
    pub fn byte(self) -> u8 {
        match self {
            TempUnit::Celsius => 0x00,
            TempUnit::Fahrenheit => 0x01,
        }
    }

    /// The letter of the CH510's text (4.10).
    pub fn letter(self) -> char {
        match self {
            TempUnit::Celsius => 'C',
            TempUnit::Fahrenheit => 'F',
        }
    }

    /// The mode byte of a temperature on a digit display.
    pub fn mode(self) -> u8 {
        match self {
            TempUnit::Celsius => mode::CELSIUS,
            TempUnit::Fahrenheit => mode::FAHRENHEIT,
        }
    }
}

/// What one digit display shows: its mode byte, the number, and the bar where it
/// has one (1 to 10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digits {
    pub mode: u8,
    pub value: u32,
    pub bar: u8,
}

/// The decimal digits of `value` (capped at what `N` digits hold), leading zeros
/// included: the digit bytes take 0 to 9 and nothing else (4.11).
fn decimal<const N: usize>(value: u32) -> [u8; N] {
    let mut v = value.min(10u32.saturating_pow(N as u32) - 1);
    let mut out = [0u8; N];
    for d in out.iter_mut().rev() {
        *d = (v % 10) as u8;
        v /= 10;
    }
    out
}

/// Mode, bar, three digits from `at`, as variants A and C lay them out.
fn put_digits(m: &mut [u8], at: usize, d: Digits) {
    m[at] = d.mode;
    m[at + 1] = d.bar.clamp(1, 10);
    m[at + 2..at + 5].copy_from_slice(&decimal::<3>(d.value));
}

/// Variant A (4.1): `10 mm bb h t o aa`, zeros to 64 bytes.
pub fn a(d: Digits, alarm: bool) -> Vec<u8> {
    let mut m = vec![0u8; LEN];
    m[0] = REPORT_ID;
    put_digits(&mut m, 1, d);
    m[6] = u8::from(alarm);
    m
}

/// Variant A-SE (4.1): the same message without the report id, written through
/// hidapi with 00 in front (65 bytes, section 3).
pub fn a_se(d: Digits, alarm: bool) -> Vec<u8> {
    let mut m = vec![0u8; 1 + LEN];
    put_digits(&mut m, 1, d);
    m[6] = u8::from(alarm);
    m
}

/// Variant G (4.2): `10 mm 00 t o aa`, two digits (`mode` is °C or load).
pub fn g(mode: u8, value: u32, alarm: bool) -> Vec<u8> {
    let mut m = vec![0u8; LEN];
    m[0] = REPORT_ID;
    m[1] = mode;
    m[3..5].copy_from_slice(&decimal::<2>(value));
    m[5] = u8::from(alarm);
    m
}

/// Variant C (4.3): the CPU display, then the GPU display; no alarm byte.
pub fn c(cpu: Digits, gpu: Digits) -> Vec<u8> {
    let mut m = vec![0u8; LEN];
    m[0] = REPORT_ID;
    put_digits(&mut m, 1, cpu);
    put_digits(&mut m, 6, gpu);
    m
}

/// The checksum of a framed message: the low byte of the sum of `bytes`, which
/// are offsets 1 (the 68) to the last payload byte (section 5).
pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |sum, &b| sum.wrapping_add(b))
}

/// A framed message (4.4): `10 68 01 kind n`, then `body` (the command and the
/// payload, `n` bytes), the checksum, `16`, zeros to 64 bytes.
fn framed(kind: u8, body: &[u8]) -> Vec<u8> {
    let n = body.len();
    let mut m = vec![0u8; LEN];
    m[..5].copy_from_slice(&[REPORT_ID, START, FRAME_CONSTANT, kind, n as u8]);
    m[5..5 + n].copy_from_slice(body);
    m[5 + n] = checksum(&m[1..5 + n]);
    m[6 + n] = END;
    m
}

/// A temperature as the framed messages carry it: a 32-bit float, big-endian, of
/// whole degrees (4.4).
pub fn temperature(whole: u16) -> [u8; 4] {
    f32::from(whole.min(999)).to_be_bytes()
}

/// The values of one framed message, or of one part of a case's (H): CPU, GPU or
/// power supply. Each in its own measure, whole, within section 8's ranges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Values {
    /// Watts.
    pub power: u16,
    /// Whole degrees in the message's unit, 0 to 999.
    pub temp: u16,
    /// Percent, 0 to 100.
    pub load: u8,
    /// MHz.
    pub clock: u16,
    /// rpm.
    pub fan: u16,
    /// The power supply's second power value (H), watts.
    pub power2: u16,
}

impl Values {
    fn load(&self) -> u8 {
        self.load.min(100)
    }
}

/// Variant L (4.5): power, unit, temperature, load. `kind` is 01 on the LD, 02 on
/// the AK400 Digital Pro.
pub fn l(kind: u8, unit: TempUnit, v: Values) -> Vec<u8> {
    let mut b = vec![SHOW, 0x02, 0x05];
    b.extend(v.power.to_be_bytes());
    b.push(unit.byte());
    b.extend(temperature(v.temp));
    b.push(v.load());
    framed(kind, &b)
}

/// Variant P (4.6): as L with the constant 08, and the clock.
pub fn p(unit: TempUnit, v: Values) -> Vec<u8> {
    let mut b = vec![SHOW, 0x02, 0x08];
    b.extend(v.power.to_be_bytes());
    b.push(unit.byte());
    b.extend(temperature(v.temp));
    b.push(v.load());
    b.extend(v.clock.to_be_bytes());
    framed(0x04, &b)
}

/// Variant Q (4.7): as P without the second constant.
pub fn q(unit: TempUnit, v: Values) -> Vec<u8> {
    let mut b = vec![SHOW, 0x02];
    b.extend(v.power.to_be_bytes());
    b.push(unit.byte());
    b.extend(temperature(v.temp));
    b.push(v.load());
    b.extend(v.clock.to_be_bytes());
    framed(0x08, &b)
}

/// A page a case shows (4.8). Pages 00 and 01 are forbidden (section 11), so they
/// can't be named.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// 02: CPU temperature, power, load and clock.
    CpuClock = 0x02,
    /// 03: CPU temperature, power, load and fan speed.
    CpuFan = 0x03,
    /// 04: GPU temperature, power, load and clock.
    Gpu = 0x04,
    /// 05: power supply temperature, power, load and fan speed.
    SupplyFan = 0x05,
    /// 06: power supply temperature, power, load and its second power value.
    SupplyPower2 = 0x06,
}

/// Variant H (4.8): the page, then every field of the CPU, the GPU and the power
/// supply, with one unit for all temperatures.
pub fn h(page: Page, unit: TempUnit, cpu: Values, gpu: Values, supply: Values) -> Vec<u8> {
    let mut b = vec![SHOW, page as u8];
    b.extend(cpu.power.to_be_bytes());
    b.push(unit.byte());
    b.extend(temperature(cpu.temp));
    b.push(cpu.load());
    b.extend(cpu.clock.to_be_bytes());
    b.extend(cpu.fan.to_be_bytes());
    b.extend(gpu.power.to_be_bytes());
    b.extend(temperature(gpu.temp));
    b.push(gpu.load());
    b.extend(gpu.clock.to_be_bytes());
    b.extend(supply.power.to_be_bytes());
    b.extend(temperature(supply.temp));
    b.push(supply.load());
    b.extend(supply.power2.to_be_bytes());
    b.extend(supply.fan.to_be_bytes());
    b.push(0x00);
    framed(0x06, &b)
}

/// The 28 dot bytes of variant M (offsets 6 to 33): bit 08 is never used.
pub type DotBytes = [u8; 28];

/// Variant M (4.9): the dot bytes as [`super::dots::pack`] lays them out.
pub fn m(dots: &DotBytes) -> Vec<u8> {
    let mut b = vec![SHOW];
    b.extend(dots.iter().map(|&d| d & !0x08));
    framed(0x05, &b)
}

/// The CH510's line of text (4.10): `HLXDATA(load,temp,0,0,C)` with CR LF, load 0
/// to 100 and the temperature 0 to 999, without leading zeros.
pub fn text(load: u8, temp: u16, unit: TempUnit) -> String {
    format!(
        "HLXDATA({},{},0,0,{})\r\n",
        load.min(100),
        temp.min(999),
        unit.letter()
    )
}

/// Variant T (section 3): 00, the text, then zeros up to the output report's
/// length `report_len` (never less than the longest text).
pub fn t(load: u8, temp: u16, unit: TempUnit, report_len: usize) -> Vec<u8> {
    let text = text(load, temp, unit);
    let mut m = vec![0u8; 1 + report_len.max(TEXT_MAX)];
    m[1..1 + text.len()].copy_from_slice(text.as_bytes());
    m
}

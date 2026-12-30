//! The PRO X 2's equaliser (feature 0x0636 version 1, section 4.11): five bands
//! written to the working slot 0x00, which the headset forgets when it is
//! switched off. It is a plain option: Candela keeps the curve the user chose and
//! sends it again whenever the headset comes back. The stored slot 0x80 is never
//! written (section 11).
//!
//! A write carries the bands and, for 44.1 and 48 kHz, the filter coefficients
//! the headset runs, made here by the recipe of section 4.11.

use candela_core::{DeviceError, DeviceOption, DeviceResult, OPTION_GROUP_AUDIO};
use serde_json::Value;
use std::f64::consts::PI;
use std::time::{Duration, Instant};

/// The working slot, the only one Candela writes.
pub(super) const WORKING_SLOT: u8 = 0x00;
/// The bands Logitech's app sends: frequency in Hz, all with the Q byte 2.
pub(super) const FREQUENCIES: [u16; 5] = [80, 240, 750, 2200, 6600];
pub(super) const Q: u8 = 2;
/// Whole dB, as function 0 reports them (`F4 0C`).
pub(super) const GAIN_MIN: i8 = -12;
pub(super) const GAIN_MAX: i8 = 12;
/// Function 0's answer, bytes 2 to 4: the gain limits and the band count this
/// driver is written for. Bytes 0 and 1 aren't understood and aren't checked.
pub(super) const INFO: [u8; 3] = [0xF4, 0x0C, 0x05];
/// Eleven bytes between the bands and the coefficients, the same in every write
/// captured; their meaning is unknown.
const MIDDLE: [u8; 11] = [
    0x05, 0x5A, 0xE3, 0x00, 0x03, 0x0E, 0x00, 0x02, 0x00, 0x00, 0x00,
];
/// The coefficient sections: section type and sample rate.
const RATES: [(u8, f64); 2] = [(0x01, 44_100.0), (0x02, 48_000.0)];
/// Head room: the first row is divided by it, the output gain multiplied.
const HEADROOM: f64 = 1.19;
/// The length of a write's inner message (section 4.11's table).
pub(super) const WRITE_LEN: usize = 256;
/// Writes at least this far apart while a band moves (section 7, step 6).
pub(super) const WRITE_GAP: Duration = Duration::from_millis(200);

/// The parameters of a write of the working slot (function 2): everything after
/// the function byte. 253 bytes, so the inner message is 256.
pub(super) fn slot_write(gains: [i8; 5]) -> Vec<u8> {
    let mut p = vec![WORKING_SLOT, FREQUENCIES.len() as u8];
    for (f, g) in FREQUENCIES.iter().zip(gains) {
        p.extend_from_slice(&f.to_be_bytes());
        p.push(g as u8);
        p.push(Q);
    }
    p.extend_from_slice(&MIDDLE);
    for (kind, fs) in RATES {
        section(&mut p, kind, fs, gains);
    }
    p
}

/// Whether `params` is a write of the working slot exactly as [`slot_write`]
/// makes it from its own bands, the gate's test of an equaliser write.
pub(super) fn is_slot_write(params: &[u8]) -> bool {
    if params.len() + 3 != WRITE_LEN {
        return false;
    }
    let Some(bands) = params.get(2..2 + 4 * FREQUENCIES.len()) else {
        return false;
    };
    let mut gains = [0i8; 5];
    for (g, band) in gains.iter_mut().zip(bands.chunks(4)) {
        *g = band[2] as i8;
    }
    gains.iter().all(|g| (GAIN_MIN..=GAIN_MAX).contains(g)) && slot_write(gains) == params
}

/// One coefficient section (section 4.11, steps 1 to 7).
fn section(out: &mut Vec<u8>, kind: u8, fs: f64, gains: [i8; 5]) {
    // 1. Each band's peaking filter, normalised by a0.
    // 2. Its b0 noted, and its b0, b1, b2 divided by it.
    let mut rows: Vec<(i8, [f64; 5])> = Vec::with_capacity(gains.len());
    let mut product = 1.0;
    for (&f, &g) in FREQUENCIES.iter().zip(&gains) {
        let a = 10f64.powf(f64::from(g) / 40.0);
        let w0 = 2.0 * PI * f64::from(f) / fs;
        let alpha = w0.sin() / (2.0 * f64::from(Q));
        let a0 = 1.0 + alpha / a;
        let b0 = (1.0 + alpha * a) / a0;
        let b1 = -2.0 * w0.cos() / a0;
        let b2 = (1.0 - alpha * a) / a0;
        let a1 = -2.0 * w0.cos() / a0;
        let a2 = (1.0 - alpha / a) / a0;
        product *= b0;
        rows.push((g, [1.0, b1 / b0, b2 / b0, a1, a2]));
    }
    // 3. Highest gain first; equal gains keep their order (a stable sort).
    rows.sort_by_key(|row| std::cmp::Reverse(row.0));
    // 4. Head room on the first row.
    for c in &mut rows[0].1[..3] {
        *c /= HEADROOM;
    }
    // 5. The output gain makes up for the b0s and the head room.
    let gain = HEADROOM * product;
    out.extend_from_slice(&[kind, 0x00, 0x35, 0x00]);
    out.extend_from_slice(&(gains.len() as u16).to_le_bytes());
    for (_, [b0, b1, b2, a1, a2]) in rows {
        for (v, bits) in [(b0, 23), (b1, 22), (b2, 23), (a1, 22), (a2, 23)] {
            out.extend_from_slice(&fixed(v, bits));
        }
    }
    out.extend_from_slice(&fixed(gain, 18));
}

/// 6 and 7: a signed 24-bit fixed-point number with `fraction` fraction bits,
/// rounded and limited to 24 bits, as bits 15-8, bits 23-16, 0x00, bits 7-0.
fn fixed(v: f64, fraction: i32) -> [u8; 4] {
    const TOP: f64 = ((1 << 23) - 1) as f64;
    let n = (v * 2f64.powi(fraction)).round().clamp(-TOP - 1.0, TOP) as i32;
    let n = (n as u32) & 0x00FF_FFFF;
    [(n >> 8) as u8, (n >> 16) as u8, 0x00, n as u8]
}

/// The presets of Logitech's app (section 4.11), gains at 80, 240, 750, 2200 and
/// 6600 Hz, and the user's own bands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Preset {
    Flat,
    BassBoost,
    TeamChat,
    Shooter,
    Moba,
    Custom,
}

impl Preset {
    pub(super) const ALL: [Preset; 6] = [
        Preset::Flat,
        Preset::BassBoost,
        Preset::TeamChat,
        Preset::Shooter,
        Preset::Moba,
        Preset::Custom,
    ];

    pub(super) fn name(self) -> &'static str {
        match self {
            Preset::Flat => "Flat",
            Preset::BassBoost => "Bass Boost",
            Preset::TeamChat => "Team Chat",
            Preset::Shooter => "Shooter",
            Preset::Moba => "MOBA",
            Preset::Custom => "Custom",
        }
    }

    /// The preset's own gains; `None` for the user's.
    pub(super) fn gains(self) -> Option<[i8; 5]> {
        match self {
            Preset::Flat => Some([0, 0, 0, 0, 0]),
            Preset::BassBoost => Some([4, 2, 0, 0, 0]),
            Preset::TeamChat => Some([-1, 2, 1, 3, 3]),
            Preset::Shooter => Some([-1, -1, 4, 3, 2]),
            Preset::Moba => Some([0, 1, 1, 2, 4]),
            Preset::Custom => None,
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.name() == name)
    }
}

/// The preset's option key.
pub(super) const OPT_PRESET: &str = "equaliser";

/// A band's option key: `equaliser_80hz`.
fn band_key(hz: u16) -> String {
    format!("{OPT_PRESET}_{hz}hz")
}

/// "80 Hz", "2.2 kHz".
fn band_label(hz: u16) -> String {
    if hz >= 1000 && hz.is_multiple_of(1000) {
        format!("{} kHz", hz / 1000)
    } else if hz >= 1000 {
        format!("{:.1} kHz", f32::from(hz) / 1000.0)
    } else {
        format!("{hz} Hz")
    }
}

/// Whether the headset has the equaliser this driver writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Found {
    /// Not looked up yet: the headset hasn't been here since the open.
    Unknown,
    /// Found, version 1, and function 0 reported the bands this driver knows.
    Yes { index: u8 },
    /// Missing, another version, or other limits: never written.
    No,
}

/// The equaliser's option and what went to the headset.
#[derive(Debug)]
pub(super) struct Equaliser {
    pub(super) found: Found,
    /// The user's choice; `None` until one arrives, and then nothing is sent.
    preset: Option<Preset>,
    /// The bands of the "Custom" preset (all 0 until the user moves one).
    custom: [i8; 5],
    /// What was sent since the headset last came back.
    pub(super) sent: Option<[i8; 5]>,
    /// When the last write went out (section 7, step 6).
    pub(super) last_write: Option<Instant>,
    /// The working slot as read when the headset came back, for the notes.
    pub(super) read: Option<[i8; 5]>,
}

impl Equaliser {
    pub(super) fn new() -> Self {
        Self {
            found: Found::Unknown,
            preset: None,
            custom: [0; 5],
            sent: None,
            last_write: None,
            read: None,
        }
    }

    /// The gains to send: the user's choice, `None` before there is one.
    pub(super) fn wanted(&self) -> Option<[i8; 5]> {
        let p = self.preset?;
        Some(p.gains().unwrap_or(self.custom))
    }

    /// Whether a write is due: the user chose something that isn't on the headset
    /// since it last came back.
    pub(super) fn due(&self) -> Option<[i8; 5]> {
        self.wanted().filter(|w| self.sent != Some(*w))
    }

    /// Whether `key` is one of the equaliser's.
    pub(super) fn owns(&self, key: &str) -> bool {
        key == OPT_PRESET || FREQUENCIES.iter().any(|&hz| band_key(hz) == key)
    }

    /// The preset, and the five bands while "Custom" is chosen. Plain options:
    /// the service keeps them and sets them again at every open.
    pub(super) fn options(&self) -> Vec<DeviceOption> {
        if self.found == Found::No {
            return Vec::new();
        }
        let names: Vec<&str> = Preset::ALL.iter().map(|p| p.name()).collect();
        let now = self.preset.unwrap_or(Preset::Flat).name();
        let mut v = vec![
            DeviceOption::choice(
                OPT_PRESET,
                "Equaliser preset",
                "The headset's equaliser: the presets of Logitech's app, or your own five \
                 bands. The headset forgets it when it is switched off, so Candela sends it \
                 again whenever the headset comes back. Nothing is sent until you choose one.",
                &names,
                now,
                Preset::Flat.name(),
            )
            .in_group(OPTION_GROUP_AUDIO),
        ];
        if self.preset == Some(Preset::Custom) {
            for (&hz, &g) in FREQUENCIES.iter().zip(&self.custom) {
                v.push(
                    DeviceOption::number(
                        band_key(hz),
                        format!("Equaliser {}", band_label(hz)),
                        "One band of your own equaliser curve, in whole decibels.",
                        (f64::from(GAIN_MIN), f64::from(GAIN_MAX), 1.0),
                        "dB",
                        f64::from(g),
                        0.0,
                    )
                    .in_group(OPTION_GROUP_AUDIO),
                );
            }
        }
        v
    }

    /// Keeps the user's choice. A band is kept for "Custom" even while another
    /// preset is chosen (its option is hidden then): saved settings come back key
    /// by key, in no order this should depend on.
    pub(super) fn set(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let bad = || DeviceError::Unsupported(format!("invalid value {value} for {key}"));
        if key == OPT_PRESET {
            self.preset = Some(value.as_str().and_then(Preset::from_name).ok_or_else(bad)?);
            return Ok(());
        }
        let i = FREQUENCIES
            .iter()
            .position(|&hz| band_key(hz) == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let g = value.as_f64().filter(|g| g.is_finite()).ok_or_else(bad)?;
        self.custom[i] = g.round().clamp(f64::from(GAIN_MIN), f64::from(GAIN_MAX)) as i8;
        Ok(())
    }

    /// The headset went away: whatever it had is gone with it.
    pub(super) fn away(&mut self) {
        self.sent = None;
        self.read = None;
    }

    /// The note about what the headset plays, when it was read.
    pub(super) fn note(&self, name: &str) -> Option<String> {
        let read = self.read?;
        let gains: Vec<String> = read.iter().map(|g| format!("{g:+}")).collect();
        let preset = Preset::ALL
            .iter()
            .find(|p| p.gains() == Some(read))
            .map(|p| format!(" ({})", p.name()))
            .unwrap_or_default();
        let whose = if self.wanted().is_some() {
            "Candela sends the curve you chose whenever it comes back."
        } else {
            "Candela changes it only when you choose a preset."
        };
        Some(format!(
            "{name}: its equaliser read {} dB at 80, 240, 750, 2200 and 6600 Hz{preset} when it \
             came back. {whose}",
            gains.join(", ")
        ))
    }
}

/// The gains of a working-slot read (function 1): `[slot, count, then per band
/// frequency (2 bytes), gain, Q]`, if its bands are the five this driver knows.
pub(super) fn read_gains(data: &[u8]) -> Option<[i8; 5]> {
    let [WORKING_SLOT, 5, bands @ ..] = data else {
        return None;
    };
    let mut gains = [0i8; 5];
    for (i, &hz) in FREQUENCIES.iter().enumerate() {
        let b = bands.get(4 * i..4 * i + 4)?;
        if u16::from_be_bytes([b[0], b[1]]) != hz {
            return None;
        }
        gains[i] = b[2] as i8;
    }
    Some(gains)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_take_the_format_of_section_4_11() {
        assert_eq!(fixed(1.0 / 1.19, 23), [0x90, 0x6B, 0x00, 0x22]);
        assert_eq!(fixed(1.0, 23), [0xFF, 0x7F, 0x00, 0xFF]);
        assert_eq!(fixed(1.19, 18), [0xC2, 0x04, 0x00, 0x8F]);
        // Negative values in two's complement, limited at the bottom too.
        assert_eq!(fixed(-1.0, 23), [0x00, 0x80, 0x00, 0x00]);
        assert_eq!(fixed(-5.0, 23), [0x00, 0x80, 0x00, 0x00]);
    }

    #[test]
    fn a_write_is_256_bytes_with_its_header() {
        for p in Preset::ALL.iter().filter_map(|p| p.gains()) {
            let w = slot_write(p);
            assert_eq!(w.len() + 3, WRITE_LEN);
            assert!(is_slot_write(&w));
        }
    }

    #[test]
    fn labels_and_keys() {
        assert_eq!(band_key(80), "equaliser_80hz");
        assert_eq!(band_label(80), "80 Hz");
        assert_eq!(band_label(2200), "2.2 kHz");
        assert_eq!(band_label(6600), "6.6 kHz");
    }

    #[test]
    fn a_read_of_the_flat_slot() {
        let flat = [
            0x00, 0x05, 0x00, 0x50, 0x00, 0x02, 0x00, 0xF0, 0x00, 0x02, 0x02, 0xEE, 0x00, 0x02,
            0x08, 0x98, 0x00, 0x02, 0x19, 0xC8, 0x00, 0x02,
        ];
        assert_eq!(read_gains(&flat), Some([0; 5]));
        assert_eq!(read_gains(&flat[..10]), None);
        let mut other = flat;
        other[3] = 0x51;
        assert_eq!(read_gains(&other), None);
    }
}

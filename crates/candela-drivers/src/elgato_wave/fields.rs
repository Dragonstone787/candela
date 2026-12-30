//! The settings of each model: the block and bytes each one sits in, how it is
//! encoded, and the Candela option it becomes (description sections 1, 4 and 9).

use candela_core::{DeviceOption, OPTION_GROUP_LIGHTING, Rgb};
use serde_json::Value;

use super::models::{Firmware, MK2_NEW, Model, PRO_DESCRIBED};
use super::wire::block;

/// The group of a microphone's own settings: the one the headset descriptions
/// propose, "audio" (section 1).
pub const OPTION_GROUP_AUDIO: &str = "audio";

/// How a setting is stored in its block. Numbers are little-endian.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Enc {
    /// Unsigned 16-bit, the value × 256 (a gain in dB, a share in percent).
    U16x256(usize),
    /// Signed 16-bit, the value × 256 (a level in dB).
    I16x256(usize),
    /// A whole number in one byte (the MK.2 family's gain, a strength, the
    /// compressor's ratio, a range or make-up gain in dB).
    Byte(usize),
    /// A signed whole number in one byte (a threshold in dB).
    SignedByte(usize),
    /// A number in sixteenths in one byte (the expander's ratio: 32 is 2:1).
    Sixteenths(usize),
    /// An attenuation in quarter dB, 0–240, shown as 0 to −60 dB.
    Atten(usize),
    /// One or more bits that are on when set (or, `inverted`, when clear).
    Bit { at: usize, mask: u8, inverted: bool },
    /// A byte that reads 1 for on and 0 for off.
    Flag(usize),
    /// One of a few byte values, by name.
    Choice { at: usize, values: &'static [(u8, &'static str)] },
    /// ClipGuard in byte 2 of an MK.2 or Pro input, by firmware (section 4.7).
    ClipGuard { at: usize, scheme: ClipScheme },
    /// The MK.2 family's mix, 0–200, shown as the microphone's share in percent.
    /// `mic_at_zero`: 0 is the microphone alone (the XLR MK.2 and Dock MK.2).
    Mix200 { at: usize, mic_at_zero: bool },
    /// A colour as red, green, blue, `copies` times in a row.
    Rgb { at: usize, copies: usize },
    /// A light level 0–255, shown in percent.
    Level(usize),
    /// An equaliser band's type, bits 1–3 of its flag byte.
    BandType(usize),
    /// An equaliser band's gain: signed, quarter dB.
    BandGain(usize),
    /// Unsigned 16-bit as it is (a frequency in Hz, a time in milliseconds).
    U16(usize),
    /// An equaliser band's Q: signed, 64 × log10(Q).
    BandQ(usize),
}

/// Where ClipGuard sits in settings byte 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipScheme {
    /// XLR MK.2 and Dock MK.2 before 1.0.15: bit 2 set is off; switching it on
    /// clears bits 2 to 4 (section 13, packet 11).
    Before115,
    /// From 1.0.15: 10 hex set is off; bit 3 is a mode never left set, and bit 2
    /// is the gain lock, kept.
    From115,
    /// The Wave:3 MK.2 and the Pro on 1.0.14: bit 2 set is off, nothing else
    /// touched.
    Bit2,
}

/// The equaliser's band types, by the value of bits 1–3. Types 6 and 7 are not
/// described: a band of such a type shows none (section 14, question 24).
pub const BAND_TYPES: [&str; 6] = ["High-pass", "Low shelf", "Bell", "Notch", "High shelf", "Low-pass"];

const DIAL_THREE: &[(u8, &str)] = &[(1, "Gain"), (2, "Headphones"), (3, "Mix")];
const DIAL_TWO: &[(u8, &str)] = &[(1, "Gain"), (2, "Headphones")];

/// How an option looks in Candela.
#[derive(Clone, Debug, PartialEq)]
pub enum Ui {
    Number { min: f64, max: f64, step: f64, unit: &'static str },
    Bool,
    Choice(Vec<&'static str>),
    Color,
}

/// One setting of one model.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub key: String,
    pub label: String,
    pub help: &'static str,
    /// The block it is in (the Neo's single block is 0).
    pub block: u16,
    pub enc: Enc,
    pub ui: Ui,
    pub group: &'static str,
    /// The device forgets it at power-off and nothing else changes it behind
    /// Candela's back for long: a plain option, which the service puts back when
    /// the device opens. Otherwise it is `on_device`.
    pub plain: bool,
    /// Its default when the description gives a power-on value; otherwise the
    /// default is the value the device had when Candela opened it.
    pub default: Option<Value>,
    /// Shown only while byte `.0` of its block reads `.1` (the Wave:1's gain word
    /// is the gain only while the dial is on gain).
    pub only_when: Option<(usize, u8)>,
    /// Read from the Wave:3's feature unit 6 instead of the block.
    pub from_feature: bool,
}

fn field(key: &str, label: &str, help: &'static str, blk: u16, enc: Enc, ui: Ui) -> Field {
    Field {
        key: key.to_string(),
        label: label.to_string(),
        help,
        block: blk,
        enc,
        ui,
        group: OPTION_GROUP_AUDIO,
        plain: false,
        default: None,
        only_when: None,
        from_feature: false,
    }
}

fn number(min: f64, max: f64, step: f64, unit: &'static str) -> Ui {
    Ui::Number { min, max, step, unit }
}

fn choice(values: &'static [(u8, &'static str)]) -> Ui {
    Ui::Choice(values.iter().map(|(_, n)| *n).collect())
}

impl Field {
    fn plain(mut self, default: Option<Value>) -> Self {
        self.plain = true;
        self.default = default;
        self
    }

    fn lighting(mut self) -> Self {
        self.group = OPTION_GROUP_LIGHTING;
        self
    }

    /// The bytes and bits this setting occupies, for the gate.
    pub fn spans(&self) -> Vec<(usize, u8)> {
        match self.enc {
            Enc::U16x256(at) | Enc::I16x256(at) | Enc::U16(at) => vec![(at, 0xFF), (at + 1, 0xFF)],
            Enc::Byte(at)
            | Enc::SignedByte(at)
            | Enc::Sixteenths(at)
            | Enc::Atten(at)
            | Enc::Flag(at)
            | Enc::Level(at)
            | Enc::BandGain(at)
            | Enc::BandQ(at)
            | Enc::Choice { at, .. }
            | Enc::Mix200 { at, .. } => vec![(at, 0xFF)],
            Enc::Bit { at, mask, .. } => vec![(at, mask)],
            Enc::BandType(at) => vec![(at, 0x0E)],
            Enc::ClipGuard { at, scheme } => vec![(
                at,
                match scheme {
                    ClipScheme::Before115 => 0x1C,
                    ClipScheme::From115 => 0x18,
                    ClipScheme::Bit2 => 0x04,
                },
            )],
            Enc::Rgb { at, copies } => (at..at + 3 * copies).map(|i| (i, 0xFF)).collect(),
        }
    }

    /// The last byte this setting needs, so a short block never panics.
    fn end(&self) -> usize {
        self.spans().iter().map(|(i, _)| i + 1).max().unwrap_or(0)
    }

    /// Its value in `data` (the block, or the feature unit's answer), if it can be
    /// told.
    pub fn decode(&self, data: &[u8]) -> Option<Value> {
        if data.len() < self.end() {
            return None;
        }
        if let Some((at, want)) = self.only_when
            && data.get(at) != Some(&want)
        {
            return None;
        }
        let u16_at = |at: usize| u16::from_le_bytes([data[at], data[at + 1]]);
        let v: Value = match self.enc {
            Enc::U16x256(at) => round2(f64::from(u16_at(at)) / 256.0).into(),
            Enc::I16x256(at) => round2(f64::from(u16_at(at) as i16) / 256.0).into(),
            Enc::Byte(at) => f64::from(data[at]).into(),
            Enc::SignedByte(at) => f64::from(data[at] as i8).into(),
            // Exact: a sixteenth needs no rounding.
            Enc::Sixteenths(at) => (f64::from(data[at]) / 16.0).into(),
            Enc::Atten(at) => (0.0 - f64::from(data[at].min(240)) / 4.0).into(),
            Enc::Bit { at, mask, inverted } => ((data[at] & mask != 0) != inverted).into(),
            Enc::Flag(at) => (data[at] != 0).into(),
            Enc::Choice { at, values } => values.iter().find(|(b, _)| *b == data[at])?.1.into(),
            Enc::ClipGuard { at, scheme } => match scheme {
                ClipScheme::From115 => data[at] & 0x10 == 0,
                ClipScheme::Before115 | ClipScheme::Bit2 => data[at] & 0x04 == 0,
            }
            .into(),
            Enc::Mix200 { at, mic_at_zero } => {
                let b = f64::from(data[at].min(200));
                let mic = if mic_at_zero { 200.0 - b } else { b };
                round2(mic / 2.0).into()
            }
            Enc::Rgb { at, .. } => Rgb::new(data[at], data[at + 1], data[at + 2]).to_string().into(),
            Enc::Level(at) => (f64::from(data[at]) * 100.0 / 255.0).round().into(),
            Enc::BandType(at) => (*BAND_TYPES.get(usize::from((data[at] >> 1) & 0x07))?).into(),
            Enc::BandGain(at) => (f64::from(data[at] as i8) / 4.0).into(),
            Enc::U16(at) => f64::from(u16_at(at)).into(),
            Enc::BandQ(at) => round2(10f64.powf(f64::from(data[at] as i8) / 64.0)).into(),
        };
        Some(v)
    }

    /// Puts `value` (already checked against the option) into `data`, changing
    /// only this setting's bytes and bits. A value the block already holds changes
    /// nothing, so stray bits stay as the device has them.
    pub fn encode(&self, data: &mut [u8], value: &Value) -> Result<(), String> {
        if data.len() < self.end() {
            return Err(format!("{}: the block is too short", self.label));
        }
        if self.decode(data).as_ref() == Some(value) {
            return Ok(());
        }
        let bad = || format!("invalid value {value} for {}", self.label);
        let num = || value.as_f64().filter(|v| v.is_finite()).ok_or_else(bad);
        let flag = || value.as_bool().ok_or_else(bad);
        let put16 = |data: &mut [u8], at: usize, v: u16| data[at..at + 2].copy_from_slice(&v.to_le_bytes());
        match self.enc {
            Enc::U16x256(at) => put16(data, at, (num()? * 256.0).round().clamp(0.0, 65535.0) as u16),
            Enc::I16x256(at) => {
                let v = (num()? * 256.0).round().clamp(-32768.0, 32767.0) as i16;
                put16(data, at, v as u16);
            }
            Enc::Byte(at) => data[at] = num()?.round().clamp(0.0, 255.0) as u8,
            Enc::SignedByte(at) => data[at] = num()?.round().clamp(-128.0, 127.0) as i8 as u8,
            Enc::Sixteenths(at) => data[at] = (num()? * 16.0).round().clamp(0.0, 255.0) as u8,
            Enc::Atten(at) => data[at] = (-num()? * 4.0).round().clamp(0.0, 240.0) as u8,
            Enc::Bit { at, mask, inverted } => {
                if flag()? != inverted {
                    data[at] |= mask;
                } else {
                    data[at] &= !mask;
                }
            }
            Enc::Flag(at) => data[at] = u8::from(flag()?),
            Enc::Choice { at, values } => {
                let name = value.as_str().ok_or_else(bad)?;
                data[at] = values.iter().find(|(_, n)| *n == name).ok_or_else(bad)?.0;
            }
            Enc::ClipGuard { at, scheme } => {
                let on = flag()?;
                data[at] = match (scheme, on) {
                    (ClipScheme::Before115, true) => data[at] & !0x1C,
                    (ClipScheme::Before115, false) => data[at] | 0x04,
                    (ClipScheme::From115, true) => data[at] & !0x18,
                    (ClipScheme::From115, false) => (data[at] & !0x08) | 0x10,
                    (ClipScheme::Bit2, true) => data[at] & !0x04,
                    (ClipScheme::Bit2, false) => data[at] | 0x04,
                };
            }
            Enc::Mix200 { at, mic_at_zero } => {
                let mic = (num()?.clamp(0.0, 100.0) * 2.0).round() as u8;
                data[at] = if mic_at_zero { 200 - mic } else { mic };
            }
            Enc::Rgb { at, copies } => {
                let c = value.as_str().and_then(Rgb::from_hex).ok_or_else(bad)?;
                for i in 0..copies {
                    data[at + 3 * i..at + 3 * i + 3].copy_from_slice(&[c.r, c.g, c.b]);
                }
            }
            Enc::Level(at) => data[at] = (num()?.clamp(0.0, 100.0) * 255.0 / 100.0).round() as u8,
            Enc::BandType(at) => {
                let name = value.as_str().ok_or_else(bad)?;
                let t = BAND_TYPES.iter().position(|n| *n == name).ok_or_else(bad)? as u8;
                data[at] = (data[at] & !0x0E) | (t << 1);
            }
            Enc::BandGain(at) => data[at] = (num()? * 4.0).round().clamp(-48.0, 48.0) as i8 as u8,
            Enc::U16(at) => put16(data, at, num()?.round().clamp(0.0, 65535.0) as u16),
            Enc::BandQ(at) => {
                let q = num()?;
                if q <= 0.0 {
                    return Err(bad());
                }
                data[at] = (64.0 * q.log10()).round().clamp(-64.0, 64.0) as i8 as u8;
            }
        }
        Ok(())
    }

    /// A number on the option's step (the device keeps whole steps).
    pub fn snap(&self, value: Value) -> Value {
        match (&self.ui, value.as_f64()) {
            (Ui::Number { min, max, step, .. }, Some(v)) if *step > 0.0 => {
                round4(((v - min) / step).round() * step + min).clamp(*min, *max).into()
            }
            _ => value,
        }
    }

    /// The Candela option, with `value` as read (`None`: not known) and `default`.
    pub fn option(&self, value: Option<Value>, default: Value) -> DeviceOption {
        let (key, label, help) = (&self.key, &self.label, self.help);
        let o = match &self.ui {
            Ui::Number { min, max, step, unit } => {
                let d = default.as_f64().unwrap_or(*min);
                DeviceOption::number(key, label, help, (*min, *max, *step), *unit, d, d)
            }
            Ui::Bool => {
                let d = default.as_bool().unwrap_or(false);
                DeviceOption::boolean(key, label, help, d, d)
            }
            Ui::Choice(names) => {
                let d = default.as_str().unwrap_or(names[0]);
                DeviceOption::choice(key, label, help, names, d, d)
            }
            Ui::Color => {
                let d = default.as_str().and_then(Rgb::from_hex).unwrap_or(Rgb::new(255, 255, 255));
                DeviceOption::color(key, label, help, d, d)
            }
        };
        let mut o = o.in_group(self.group);
        if self.plain {
            if let Some(v) = value {
                o.value = v;
            }
            o
        } else {
            o.on_device(value)
        }
    }
}

/// Two decimals; never a negative zero.
fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0 + 0.0
}

/// Four decimals, enough for the finest step here (a sixteenth, 0.0625); never a
/// negative zero.
fn round4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0 + 0.0
}

const GAIN_HELP: &str = "The microphone preamp's gain. The dial and the computer's volume control change it too.";
const MUTE_HELP: &str = "Silences the microphone, like a tap on the device.";
const HEADPHONES_HELP: &str = "The level of the headphone output.";
const MIX_HELP: &str = "How much of the microphone you hear in the headphones, against the computer's sound.";
const DIAL_HELP: &str = "What turning the dial changes.";
const CLIPGUARD_HELP: &str = "Lowers the gain by itself when the voice gets too loud to keep it from clipping.";
const LOW_IMPEDANCE_HELP: &str = "For headphones with a low impedance. Leave it off unless your headphones need it.";
/// The MK.2's bit: which of its two values is the stronger output is open
/// (section 14, question 30).
const OUTPUT_POWER_HELP: &str = "Switches the headphone output between its normal power and a higher one, which \
    raises the output for high-impedance headphones (it can get much louder). Which position is the higher one isn't \
    confirmed: turn the level down before you change it, and don't use the louder one with sensitive in-ears.";
const LOW_CUT_HELP: &str = "Filters out rumble below the voice.";
const GAIN_LOCK_HELP: &str =
    "Keeps the computer's volume control from changing the gain; Candela and the device can still change it.";
const VOICE_TUNE_HELP: &str = "Elgato's voice processing on the device.";
const STRENGTH_HELP: &str = "How strongly voice tune works.";
const EXPANDER_HELP: &str = "Turns quiet background noise down further between words.";
const EXPANDER_THRESHOLD_HELP: &str = "The expander turns down sound quieter than this.";
const EXPANDER_RATIO_HELP: &str = "How hard the expander turns down sound below the threshold; at 1:1 it does nothing.";
const EXPANDER_ATTACK_HELP: &str = "How quickly the expander lets sound through once it rises above the threshold.";
const EXPANDER_RELEASE_HELP: &str = "How quickly the expander turns sound down once it falls below the threshold.";
const EXPANDER_RANGE_HELP: &str = "The most the expander turns sound down.";
const COMPRESSOR_HELP: &str = "Evens out loud and quiet speech.";
const COMPRESSOR_THRESHOLD_HELP: &str = "The compressor turns down sound louder than this.";
const COMPRESSOR_RATIO_HELP: &str =
    "How hard the compressor turns down sound above the threshold: at 4:1, 4 dB more in gives 1 dB more out.";
const COMPRESSOR_ATTACK_HELP: &str = "How quickly the compressor turns down sound that rises above the threshold.";
const COMPRESSOR_RELEASE_HELP: &str = "How quickly the compressor lets go once the sound falls below the threshold.";
const MAKEUP_HELP: &str = "Lifts the sound after the compressor, to make up for what it took off.";
const EQ_HELP: &str = "The device's four-band equaliser.";
const BAND_HELP: &str = "Switches this band on.";
const BAND_TYPE_HELP: &str = "The band's filter.";
const BAND_GAIN_HELP: &str = "How much the band lifts or cuts (bells and shelves).";
const BAND_FREQ_HELP: &str = "The band's frequency.";
const BAND_Q_HELP: &str = "How narrow the band is: higher is narrower.";
const RING_HELP: &str = "Not saved on the device: it shows its own colour again after its power is cut.";
const NEO_LIGHT_HELP: &str = "Not saved on the device: it goes back to its own level after its power is cut.";

/// The settings of `model` with this firmware (`None`: unknown), in the order the
/// options are listed.
pub fn fields(model: Model, fw: Option<Firmware>) -> Vec<Field> {
    match model {
        Model::WaveXlr => wave_xlr(),
        Model::XlrDock => xlr_dock(),
        Model::Wave3 => wave3(),
        Model::Wave1 => wave1(),
        Model::Neo => neo(),
        Model::Wave3Mk2 | Model::XlrMk2 | Model::DockMk2 => mk2(model, fw),
        Model::Pro => pro(fw),
    }
}

/// The Wave XLR and the XLR Dock forget their settings at power-off, so by the
/// lead's answer every setting is a plain option: the service puts back at open
/// the values the user set in Candela (section 14, question 21), but never a
/// louder headphone level or an unmuted microphone. Where no power-on
/// value is described, the default is the value read at open (question 22).
fn wave_xlr() -> Vec<Field> {
    let b = block::ZERO;
    let colour = |key: &str, label: &str, at: usize, copies: usize, default: &str| {
        field(key, label, RING_HELP, b, Enc::Rgb { at, copies }, Ui::Color)
            .lighting()
            .plain(Some(default.into()))
    };
    vec![
        field("gain", "Gain", GAIN_HELP, b, Enc::U16x256(0), number(0.0, 75.0, 0.5, "dB")).plain(None),
        field("mute", "Microphone muted", MUTE_HELP, b, Enc::Flag(4), Ui::Bool).plain(None),
        field("clipguard", "ClipGuard", CLIPGUARD_HELP, b, Enc::Flag(5), Ui::Bool).plain(Some(true.into())),
        field("headphones", "Headphone level", HEADPHONES_HELP, b, Enc::I16x256(9), number(-60.0, 0.0, 0.5, "dB"))
            .plain(None),
        field("mix", "Microphone in the headphones", MIX_HELP, b, Enc::U16x256(12), number(0.0, 100.0, 1.0, "%"))
            .plain(Some(0.0.into())),
        field("dial", "Dial controls", DIAL_HELP, b, Enc::Choice { at: 14, values: DIAL_THREE }, choice(DIAL_THREE))
            .plain(Some("Gain".into())),
        field("low_impedance", "Low impedance headphone output", LOW_IMPEDANCE_HELP, b, Enc::Flag(33), Ui::Bool)
            .plain(None),
        colour("ring_normal", "Ring colour", 18, 3, "#ffffff"),
        colour("ring_muted", "Ring colour while muted", 15, 1, "#ff0000"),
        colour("ring_clipguard", "Ring colour while ClipGuard works", 29, 1, "#ff3700"),
    ]
}

fn xlr_dock() -> Vec<Field> {
    let b = block::ZERO;
    vec![
        field("gain", "Gain", GAIN_HELP, b, Enc::U16x256(0), number(0.0, 75.0, 0.5, "dB")).plain(None),
        field("mute", "Microphone muted", MUTE_HELP, b, Enc::Flag(4), Ui::Bool).plain(None),
        field("headphones", "Headphone level", HEADPHONES_HELP, b, Enc::I16x256(9), number(-60.0, 0.0, 0.5, "dB"))
            .plain(None),
        field("low_impedance", "Low impedance headphone output", LOW_IMPEDANCE_HELP, b, Enc::Flag(33), Ui::Bool)
            .plain(None),
    ]
}

fn wave3() -> Vec<Field> {
    let b = block::ZERO;
    let mut gain = field("gain", "Gain", GAIN_HELP, b, Enc::U16x256(0), number(0.0, 40.0, 0.5, "dB"));
    gain.from_feature = true;
    vec![
        gain,
        field("mute", "Microphone muted", MUTE_HELP, b, Enc::Flag(4), Ui::Bool),
        field("clipguard", "ClipGuard", CLIPGUARD_HELP, b, Enc::Flag(5), Ui::Bool),
        field("headphones", "Headphone level", HEADPHONES_HELP, b, Enc::I16x256(7), number(-60.0, 0.0, 0.5, "dB")),
        field(
            "headphones_muted",
            "Headphones muted",
            "The device also mutes them when the level reaches the bottom.",
            b,
            Enc::Flag(9),
            Ui::Bool,
        ),
        field("mix", "Microphone in the headphones", MIX_HELP, b, Enc::U16x256(10), number(0.0, 100.0, 1.0, "%")),
        field("dial", "Dial controls", DIAL_HELP, b, Enc::Choice { at: 12, values: DIAL_THREE }, choice(DIAL_THREE)),
    ]
}

fn wave1() -> Vec<Field> {
    let b = block::ZERO;
    let mut gain = field("gain", "Gain", GAIN_HELP, b, Enc::U16x256(0), number(0.0, 40.0, 0.5, "dB"));
    // The block's word follows the dial; it is the gain only while the dial is on
    // gain (section 4.4), and the feature unit read is described for the Wave:3
    // only (section 14, question 17).
    gain.only_when = Some((12, 1));
    vec![
        gain,
        field("mute", "Microphone muted", MUTE_HELP, b, Enc::Flag(4), Ui::Bool),
        field("headphones", "Headphone level", HEADPHONES_HELP, b, Enc::I16x256(7), number(-60.0, 0.0, 0.5, "dB")),
        field("dial", "Dial controls", DIAL_HELP, b, Enc::Choice { at: 12, values: DIAL_TWO }, choice(DIAL_TWO)),
    ]
}

fn neo() -> Vec<Field> {
    let b = block::ZERO;
    let light = |key: &str, label: &str, at: usize| {
        field(key, label, NEO_LIGHT_HELP, b, Enc::Level(at), number(0.0, 100.0, 1.0, "%"))
            .lighting()
            // The factory level, 32 hex, is 20 %.
            .plain(Some(20.0.into()))
    };
    vec![
        field("gain", "Gain", GAIN_HELP, b, Enc::I16x256(0), number(0.0, 30.0, 1.0, "dB")),
        field(
            "mute",
            "Microphone muted",
            "Silences the microphone, like a tap on the touch pad.",
            b,
            Enc::Flag(4),
            Ui::Bool,
        ),
        field("headphones", "Headphone level", HEADPHONES_HELP, b, Enc::I16x256(7), number(-60.0, 0.0, 0.375, "dB")),
        field("headphones_muted", "Headphones muted", "Silences the headphone output.", b, Enc::Flag(9), Ui::Bool),
        light("light_live", "Light level while live", 16),
        light("light_muted", "Light level while muted", 17),
    ]
}

/// One of the expander's or compressor's own settings in an MK.2 input: key, label,
/// help, its byte in the input and how it is kept there, and its range, step and
/// unit.
type Dynamic = (&'static str, &'static str, &'static str, usize, fn(usize) -> Enc, (f64, f64, f64, &'static str));

/// Both thresholds: signed whole dB, −60 to −1.
const THRESHOLD: (f64, f64, f64, &str) = (-60.0, -1.0, 1.0, "dB");

/// The expander's settings, bytes 3–9 of an input (section 4.7): the threshold,
/// the ratio in sixteenths (16–48, 1:1 to 3:1, so a slider in sixteenths), attack
/// and release in milliseconds (16-bit little-endian, section 4), the range in dB.
const EXPANDER_SETTINGS: [Dynamic; 5] = [
    ("expander_threshold", "Expander threshold", EXPANDER_THRESHOLD_HELP, 3, Enc::SignedByte, THRESHOLD),
    ("expander_ratio", "Expander ratio", EXPANDER_RATIO_HELP, 4, Enc::Sixteenths, (1.0, 3.0, 0.0625, ":1")),
    ("expander_attack", "Expander attack", EXPANDER_ATTACK_HELP, 5, Enc::U16, (1.0, 200.0, 1.0, "ms")),
    ("expander_release", "Expander release", EXPANDER_RELEASE_HELP, 7, Enc::U16, (10.0, 1000.0, 1.0, "ms")),
    ("expander_range", "Expander range", EXPANDER_RANGE_HELP, 9, Enc::Byte, (0.0, 60.0, 1.0, "dB")),
];

/// The compressor's settings, bytes 11–17 of an input (section 4.7): the
/// threshold, the ratio as a whole number (1–20), attack and release in
/// milliseconds, the make-up gain in dB. Byte 10 between them is voice tune's.
const COMPRESSOR_SETTINGS: [Dynamic; 5] = [
    ("compressor_threshold", "Compressor threshold", COMPRESSOR_THRESHOLD_HELP, 11, Enc::SignedByte, THRESHOLD),
    ("compressor_ratio", "Compressor ratio", COMPRESSOR_RATIO_HELP, 12, Enc::Byte, (1.0, 20.0, 1.0, ":1")),
    ("compressor_attack", "Compressor attack", COMPRESSOR_ATTACK_HELP, 13, Enc::U16, (1.0, 300.0, 1.0, "ms")),
    ("compressor_release", "Compressor release", COMPRESSOR_RELEASE_HELP, 15, Enc::U16, (50.0, 1000.0, 1.0, "ms")),
    ("compressor_make_up_gain", "Compressor make-up gain", MAKEUP_HELP, 17, Enc::Byte, (0.0, 20.0, 1.0, "dB")),
];

/// One input's settings in the MK.2 layout, starting at byte `base` of block 0004.
/// The Pro's two inputs put `prefix` before their keys ("xlr1_") and `suffix`
/// after their labels (" (XLR 1)").
fn input(model: Model, fw: Option<Firmware>, base: usize, prefix: &str, suffix: &str) -> Vec<Field> {
    let f = |key: &str, label: &str, help: &'static str, enc: Enc, ui: Ui| {
        field(&format!("{prefix}{key}"), &format!("{label}{suffix}"), help, block::SETTINGS, enc, ui)
    };
    let bit = |at: usize, mask: u8| Enc::Bit { at: base + at, mask, inverted: false };
    let top = if model == Model::Wave3Mk2 { 40.0 } else { 80.0 };
    // The Wave:3 MK.2's low cut is bit 1, which is phantom power on the XLR models;
    // their low cut is bit 4, which is never written on the Wave:3 MK.2.
    let low_cut = if model == Model::Wave3Mk2 { 0x02 } else { 0x10 };
    let mut out = vec![
        f("gain", "Gain", GAIN_HELP, Enc::Byte(base), number(0.0, top, 1.0, "dB")),
        f("mute", "Microphone muted", MUTE_HELP, bit(1, 0x01), Ui::Bool),
        f("low_cut", "Low cut", LOW_CUT_HELP, bit(1, low_cut), Ui::Bool),
    ];
    let scheme = match (model, fw) {
        (_, None) => None,
        (Model::XlrMk2 | Model::DockMk2, Some(v)) if v >= MK2_NEW => Some(ClipScheme::From115),
        (Model::XlrMk2 | Model::DockMk2, Some(_)) => Some(ClipScheme::Before115),
        // Mapped from the XLR MK.2 on the Wave:3 MK.2; described on the Pro's 1.0.14
        // only (section 14, questions 14 and 19).
        (Model::Wave3Mk2, Some(_)) => Some(ClipScheme::Bit2),
        (Model::Pro, Some(v)) if v == PRO_DESCRIBED => Some(ClipScheme::Bit2),
        _ => None,
    };
    // Never without the firmware: the same bit is ClipGuard or the gain lock.
    if let Some(scheme) = scheme {
        let enc = Enc::ClipGuard { at: base + 2, scheme };
        out.push(f("clipguard", "ClipGuard", CLIPGUARD_HELP, enc, Ui::Bool));
    }
    if scheme == Some(ClipScheme::From115) {
        out.push(f("gain_lock", "Gain lock", GAIN_LOCK_HELP, bit(2, 0x04), Ui::Bool));
    }
    out.push(f("voice_tune", "Voice tune", VOICE_TUNE_HELP, bit(1, 0x40), Ui::Bool));
    let strength = number(0.0, 100.0, 1.0, "%");
    out.push(f("voice_tune_strength", "Voice tune strength", STRENGTH_HELP, Enc::Byte(base + 10), strength));
    // The equaliser and the dynamics only where they run on the unit, the switches
    // too (section 14, question 19). The expander's and compressor's own settings
    // follow their switches, on the MK.2 family only: section 1 offers them on all
    // three models, though they were measured on the Wave:3 MK.2 alone and the XLR
    // MK.2 and Dock MK.2 only hold the same factory values (section 4.7; question
    // 28). The Pro's table doesn't offer them, so its bytes 3–9 and 11–17 are never
    // written (question 29).
    if model.processing_on_unit(fw) {
        let dynamics = model.dynamics_settings(fw);
        let setting = |(key, label, help, at, enc, (min, max, step, unit)): Dynamic| {
            f(key, label, help, enc(base + at), number(min, max, step, unit))
        };
        out.push(f("expander", "Expander", EXPANDER_HELP, bit(1, 0x20), Ui::Bool));
        if dynamics {
            out.extend(EXPANDER_SETTINGS.map(setting));
        }
        out.push(f("compressor", "Compressor", COMPRESSOR_HELP, bit(1, 0x80), Ui::Bool));
        if dynamics {
            out.extend(COMPRESSOR_SETTINGS.map(setting));
        }
        out.push(f("eq", "Equaliser", EQ_HELP, bit(2, 0x01), Ui::Bool));
        for n in 1..=4usize {
            let at = base + 18 + 5 * (n - 1);
            let on = Enc::Bit { at, mask: 0x01, inverted: false };
            let kind = Ui::Choice(BAND_TYPES.to_vec());
            out.extend([
                f(&format!("eq{n}_on"), &format!("EQ band {n}"), BAND_HELP, on, Ui::Bool),
                f(&format!("eq{n}_type"), &format!("EQ band {n} type"), BAND_TYPE_HELP, Enc::BandType(at), kind),
                f(
                    &format!("eq{n}_gain"),
                    &format!("EQ band {n} gain"),
                    BAND_GAIN_HELP,
                    Enc::BandGain(at + 1),
                    number(-12.0, 12.0, 0.25, "dB"),
                ),
                f(
                    &format!("eq{n}_freq"),
                    &format!("EQ band {n} frequency"),
                    BAND_FREQ_HELP,
                    Enc::U16(at + 2),
                    number(20.0, 20000.0, 1.0, "Hz"),
                ),
                f(
                    &format!("eq{n}_q"),
                    &format!("EQ band {n} Q"),
                    BAND_Q_HELP,
                    Enc::BandQ(at + 4),
                    number(0.1, 10.0, 0.01, ""),
                ),
            ]);
        }
    }
    out
}

fn mk2(model: Model, fw: Option<Firmware>) -> Vec<Field> {
    let mut out = input(model, fw, 0, "", "");
    let level = number(-60.0, 0.0, 0.25, "dB");
    out.push(field("headphones", "Headphone level", HEADPHONES_HELP, block::LEVELS, Enc::Atten(0), level));
    if model != Model::Wave3Mk2 {
        let bit = Enc::Bit { at: 1, mask: 0x02, inverted: false };
        let label = "Headphone output power mode";
        out.push(field("low_impedance", label, OUTPUT_POWER_HELP, block::LEVELS, bit, Ui::Bool));
    }
    // 0 is the microphone alone on the two XLR models, the computer alone on the
    // Wave:3 MK.2.
    let mix = Enc::Mix200 { at: 0, mic_at_zero: model != Model::Wave3Mk2 };
    let share = number(0.0, 100.0, 1.0, "%");
    out.push(field("mix", "Microphone in the headphones", MIX_HELP, block::MIX, mix, share));
    out
}

fn pro(fw: Option<Firmware>) -> Vec<Field> {
    let s = block::SETTINGS;
    let l = block::LEVELS;
    let level = |key: &str, label: &str, help: &'static str, blk: u16, at: usize| {
        field(key, label, help, blk, Enc::Atten(at), number(-60.0, 0.0, 0.25, "dB"))
    };
    let lock = |key: &str, label: &str, mask: u8| {
        let help = "Keeps the computer's volume control from changing this level.";
        field(key, label, help, s, Enc::Bit { at: 77, mask, inverted: false }, Ui::Bool)
    };
    let mut out = input(Model::Pro, fw, 0, "xlr1_", " (XLR 1)");
    out.extend(input(Model::Pro, fw, 38, "xlr2_", " (XLR 2)"));
    let line_in = "The Line In input's gain; Elgato's software stops at 20 dB.";
    out.extend([
        field("line_in_gain", "Line In gain", line_in, s, Enc::Byte(76), number(0.0, 20.0, 1.0, "dB")),
        lock("line_in_lock", "Line In level lock", 0x08),
        level("usb_aux", "USB Aux level", "The level of the USB Aux input.", s, 79),
        lock("usb_aux_lock", "USB Aux level lock", 0x04),
        level("headphones_1", "Headphones 1 level", HEADPHONES_HELP, l, 0),
        level("headphones_2", "Headphones 2 level", HEADPHONES_HELP, l, 2),
        level("line_out", "Line Out level", "The level of the Line Out.", l, 4),
    ]);
    out
}

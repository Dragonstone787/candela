//! The SteelSeries headsets' settings (sidetone, microphone level, volume
//! limiter, auto-off, mute light, equaliser, noise cancelling and
//! transparency), family by family (S1–S17), and what they report (ChatMix, the
//! microphone's mute, a base's spare battery).
//!
//! Written from the clean-room description
//! `docs/protocols/steelseries-headsets.md` (the section numbers in this module
//! are that file's) and Candela's own code. Every setting is experimental until
//! it has been tried on hardware; those section 6 marks "vendor" (taken from
//! SteelSeries' own device descriptions, not yet heard on hardware) say so in
//! their help.
//!
//! # What goes out
//!
//! - Only the messages of section 6 that change a setting at once, never a save
//!   (section 11): every report passes [`gate::allowed`], through
//!   [`super::protocol::allowed`], right before it is written.
//! - Only the settings the user set in Candela, never a default (section 7, step
//!   5): one message each, 50 ms apart (section 8), and while a slider moves at
//!   most one per setting every 100 ms, always the last value. A band never
//!   picks an equaliser preset: where there are presets, the user chooses
//!   Custom to hear the bands.
//! - The reads of sections 4.2 and 10: the status, and the settings a family
//!   reports, shown as the options' values until the user sets them.
//!
//! # The headset comes and goes
//!
//! Behind a dongle or base the headset forgets what it was sent once it is
//! switched off (section 3). The status and the pushed reports (section 4.3)
//! tell when it goes and comes back; then Candela waits 1.5 s, reads the status
//! until it answers connected (up to 10 times, the family's gap apart) and sends
//! the user's values again, at most once every 5 s (section 7). While it is away
//! a change is kept for its return, and `set_option` says so.
//!
//! # Not in this version
//!
//! Software ChatMix (its commands are never sent), the parametric equalisers and
//! the GameHubs' named slots, the first-generation Nova 7's equaliser, the
//! screens, the Bluetooth and radio options, the Arctis 5's and wired Arctis
//! Pro's codec, and the first Arctis Pro GameDAC (sections 1 and 6).

use super::models::{Audio, Line};
use super::protocol::{self, Message, Power};
use super::{BATTERY_EVERY, READ_LEN, SteelSeries, millis};
use crate::hid_util::{HidIo, classify};
use candela_core::device::Battery;
use candela_core::sensor::{SensorKind, SensorReading};
use candela_core::{DeviceError, DeviceOption, DeviceResult, OPTION_GROUP_AUDIO};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

pub(super) mod gate;
#[cfg(test)]
mod tests;

// ---------------------------------------------------------------------------
// Timing (sections 7 and 8).

/// The keepalive of a headset with settings: the service calls
/// [`candela_core::Device::keepalive`] at half of it, which reads what the
/// headset pushed and sends what is due. Nothing goes out unless something is
/// due.
pub(super) const SETTINGS_TICK: Duration = Duration::from_millis(500);
/// While a slider moves, one setting goes out at most this often, always with
/// its last value (section 7, a guess).
pub(super) const SLIDER_GAP: Duration = Duration::from_millis(100);
/// From a headset's link coming back to its first status read (section 7).
pub(super) const LINK_SETTLE: Duration = Duration::from_millis(1500);
/// Status reads after a reconnect, until one says connected (section 7).
pub(super) const PROBES: u8 = 10;
/// The status of a wireless headset that pushes nothing Candela reads is read this
/// often once the user set something: it is the only sign that the headset was
/// switched off and on and forgot it (section 7; 3 s in one source).
pub(super) const POLL_EVERY: Duration = Duration::from_secs(5);
/// The user's values go out again at most this often (section 7).
pub(super) const RESEND_EVERY: Duration = Duration::from_secs(5);
/// A pushed value this soon after Candela sent that setting is taken for the
/// echo of its own write, not for a change made on the device (Candela's guess,
/// question 5).
pub(super) const ECHO: Duration = Duration::from_secs(1);
/// The most reports read for one reply, or in one look for pushed reports.
const MAX_REPORTS: usize = 64;

/// What `set_option` answers while the headset is away; the value is kept.
pub(super) const AWAY: &str =
    "the headset is off or out of range: Candela sends this when it is back";

/// How long a family's firmware needs after the device appears, before its
/// first message (section 8).
pub(super) fn appear_wait(audio: Audio) -> Duration {
    Duration::from_millis(match audio {
        Audio::S2 => 1000,
        Audio::S4 => 200,
        Audio::S5 => 1500,
        Audio::S11 => 3000,
        Audio::S14 | Audio::S15 | Audio::S16 { .. } => 5000,
        _ => 100,
    })
}

/// The pause between status reads after a reconnect (section 8). `None` where
/// section 8 gives none: then the status is read once (question 26).
pub(super) fn retry_gap(audio: Audio) -> Option<Duration> {
    let ms = match audio {
        Audio::S9 | Audio::S10 | Audio::S11 | Audio::S12 { .. } | Audio::S14 => 100,
        Audio::S4 | Audio::S13 { .. } => 200,
        Audio::S16 { .. } | Audio::S17 => 500,
        Audio::S1 | Audio::S2 | Audio::S3 { .. } | Audio::S5 | Audio::S8 | Audio::S15 => {
            return None;
        }
    };
    Some(Duration::from_millis(ms))
}

// ---------------------------------------------------------------------------
// The families.

/// A headset on a cable, or a DAC: there whenever the device is.
fn wired(audio: Audio) -> bool {
    matches!(audio, Audio::S8 | Audio::S15)
}

/// An Arctis Nova Pro base or DAC, whose screen the LCD crate drives over the same
/// interface: the two drivers take turns (`turns.rs`).
pub(super) fn has_screen(audio: Audio) -> bool {
    matches!(audio, Audio::S14 | Audio::S15)
}

/// A base station, DAC or GameHub: it keeps a copy of the settings and reports
/// it with the headset off, and pushes 07 reports (sections 3 and 4.3).
fn base(audio: Audio) -> bool {
    matches!(audio, Audio::S14 | Audio::S15 | Audio::S16 { .. })
}

/// Families whose pushed reports Candela reads (section 4.3). The others push
/// nothing Candela can decode (section 7).
pub(super) fn pushes(audio: Audio) -> bool {
    !matches!(
        audio,
        Audio::S1 | Audio::S2 | Audio::S4 | Audio::S5 | Audio::S8
    )
}

/// The dongles that push a setting changed on the headset (section 4.3).
fn setting_pushes(audio: Audio) -> bool {
    matches!(audio, Audio::S9 | Audio::S11 | Audio::S13 { .. })
}

/// The dongles whose pushed `B7` and `BB` carry the status's bytes 2 and 3
/// (battery, charging). On the Nova 3 Wireless and Nova 5 status byte 2 is
/// unused, so there they aren't read (question 23).
fn battery_pushes(audio: Audio) -> bool {
    matches!(
        audio,
        Audio::S3 { .. } | Audio::S10 | Audio::S12 { .. } | Audio::S13 { .. }
    )
}

/// The first of the status's two ChatMix bytes (section 4.2), for the dongles
/// whose dial is ChatMix.
fn chatmix_at(audio: Audio) -> Option<usize> {
    match audio {
        Audio::S3 { chatmix: true, .. }
        | Audio::S10
        | Audio::S12 { p: false }
        | Audio::S13 { p: false } => Some(4),
        Audio::S9 | Audio::S11 => Some(5),
        _ => None,
    }
}

/// A request's buffer length where the descriptor declares none (section 3;
/// the battery reads keep `steelseries.md`'s, question 25).
fn request_len(audio: Audio) -> usize {
    match audio {
        Audio::S1 | Audio::S2 | Audio::S5 => 31,
        Audio::S8 | Audio::S14 | Audio::S15 | Audio::S16 { .. } => 64,
        _ => 65,
    }
}

/// Where a family pushes its reports when that is a collection of its own
/// (section 2): interface 5 beside a dongle's request interface; on Windows the
/// FF00:0001 collection of a base's request interface, while on Linux those
/// come on the request handle. `None`: nowhere else.
pub(super) fn push_interface(audio: Audio, request: i32) -> Option<i32> {
    match audio {
        Audio::S3 { .. }
        | Audio::S9
        | Audio::S10
        | Audio::S11
        | Audio::S12 { .. }
        | Audio::S13 { .. }
        | Audio::S17 => Some(5),
        Audio::S14 | Audio::S15 | Audio::S16 { .. } if cfg!(windows) => Some(request),
        _ => None,
    }
}

/// The push collection's usage page and usage (section 2; the Arctis 7+'s is a
/// guess, question 20).
pub(super) const PUSH_USAGE: (u16, u16) = (0xFF00, 0x0001);

// ---------------------------------------------------------------------------
// The settings (section 6).

pub(super) const SIDETONE: &str = "sidetone";
pub(super) const SIDETONE_ON_EAR: &str = "sidetone_on_ear";
pub(super) const MICROPHONE: &str = "microphone_level";
pub(super) const LIMITER: &str = "volume_limiter";
pub(super) const NOISE: &str = "noise_mode";
pub(super) const ANC: &str = "anc_level";
pub(super) const TRANSPARENCY: &str = "transparency";
pub(super) const MUTE_LIGHT: &str = "mute_light";
pub(super) const AUTO_OFF: &str = "auto_off";
pub(super) const EQ_PRESET: &str = "eq_preset";
pub(super) const BANDS: [&str; 10] = [
    "equaliser_band_1",
    "equaliser_band_2",
    "equaliser_band_3",
    "equaliser_band_4",
    "equaliser_band_5",
    "equaliser_band_6",
    "equaliser_band_7",
    "equaliser_band_8",
    "equaliser_band_9",
    "equaliser_band_10",
];
const BAND_LABELS: [&str; 10] = [
    "Equaliser band 1",
    "Equaliser band 2",
    "Equaliser band 3",
    "Equaliser band 4",
    "Equaliser band 5",
    "Equaliser band 6",
    "Equaliser band 7",
    "Equaliser band 8",
    "Equaliser band 9",
    "Equaliser band 10",
];
/// The equaliser's preset and bands go out together, as one slot.
const EQ: &str = "eq";

const HELP_SIDETONE: &str = "How much of your own voice you hear in the headset.";
const HELP_SIDETONE_LEVEL: &str =
    "How much of your own voice you hear in the headset; 0 switches it off.";
const HELP_MIC: &str = "How loud your microphone is.";
const HELP_LIMITER: &str = "Keeps the headset's volume below a level that is safe for your hearing. \
    Without it the headset can play much louder.";
const HELP_AUTO_OFF: &str =
    "Switches the headset off after this many minutes without sound; 0: never.";
const HELP_AUTO_OFF_STEPS: &str = "Switches the headset off after this long without sound.";
const HELP_MUTE_LIGHT: &str = "How bright the light that shows a muted microphone is.";
const HELP_NOISE: &str =
    "Noise cancelling shuts out the sound around you; transparency lets it in.";
const HELP_ANC: &str = "How strongly noise cancelling works.";
const HELP_TRANSPARENCY: &str = "How much of the sound around you transparency lets in.";
const HELP_PRESET: &str = "The equaliser's curve. Custom uses the bands.";
const HELP_PRESET_SLOTS: &str = "One of the headset's own equaliser presets.";
const HELP_BAND: &str =
    "One band of the custom equaliser, in dB. It sounds with the Custom preset.";
const HELP_BAND_ALWAYS: &str = "One band of the equaliser, in dB.";
/// Added to the help of the settings section 6 marks "vendor".
const UNTESTED: &str = " Not yet tested on hardware.";

const SIDETONE_STEPS: &[&str] = &["Off", "Low", "Medium", "High"];
const NOISE_MODES: &[&str] = &["Off", "Transparency", "Noise cancelling"];
const STRENGTHS: &[&str] = &["Low", "Medium", "High"];
/// A base's auto-off index 0–6 (section 6).
const AUTO_OFF_STEPS: &[&str] = &[
    "Never",
    "1 minute",
    "5 minutes",
    "10 minutes",
    "15 minutes",
    "30 minutes",
    "60 minutes",
];
/// The Arctis 9's presets 0–4, whose names no source gives (section 4.4).
const SLOT_PRESETS: &[&str] = &["Preset 1", "Preset 2", "Preset 3", "Preset 4", "Preset 5"];
/// Candela's presets for the curves sent as band bytes (S3, S8), Custom last.
const CURVE_PRESETS: &[&str] = &["Flat", "Bass boost", "Focus", "Smiley", "Custom"];
/// The base's presets, by their number (section 4.4): 4 is custom.
const BASE_PRESETS: &[&str] = &[
    "Flat",
    "Bass boost",
    "Focus",
    "Smiley",
    "Custom",
    "Apex Legends",
    "Baldur's Gate 3",
    "Modern Warfare II",
    "Warzone 2",
    "Destiny 2",
    "Diablo IV",
    "Fortnite",
    "Footsteps (FPS)",
    "GTA V",
    "Minecraft",
    "Overwatch 2",
    "PUBG",
    "Siege",
    "Rocket League",
];
/// Custom's place in both lists.
const CUSTOM: usize = 4;

/// The Arctis 7+ family's curves as band bytes (section 4.4), in the order of
/// [`CURVE_PRESETS`].
const S3_CURVES: &[&[u8]] = &[
    &[0x18; 10],
    &[0x1F, 0x20, 0x1A, 0x15, 0x15, 0x16, 0x16, 0x16, 0x16, 0x23],
    &[0x0E, 0x16, 0x11, 0x13, 0x20, 0x24, 0x1F, 0x11, 0x18, 0x11],
    &[0x1E, 0x1B, 0x15, 0x10, 0x10, 0x13, 0x1B, 0x1E, 0x20, 0x1F],
];
/// The Nova 3's (section 4.4), in the same order.
const S8_CURVES: &[&[u8]] = &[
    &[0x14; 6],
    &[0x1C, 0x19, 0x11, 0x14, 0x14, 0x14],
    &[0x0C, 0x0D, 0x11, 0x18, 0x1C, 0x14],
    &[0x1A, 0x17, 0x0F, 0x12, 0x17, 0x1A],
];

/// What the user picks.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Input {
    /// `min..=max` in steps of `step`. Its units are the value ÷ `step`.
    Number {
        min: f64,
        max: f64,
        step: f64,
        unit: &'static str,
        default: f64,
    },
    /// The volume limiter's off or on: units 0 and 1. On by default, so that a
    /// reset never switches a hearing protection off; until it is read or set its
    /// state is unknown, never shown as off or on.
    Switch,
    /// One of `options`: units the index.
    Choice {
        options: &'static [&'static str],
        default: usize,
    },
}

impl Input {
    /// The units of `value`, if it fits.
    fn units(self, value: &Value) -> Option<i64> {
        match self {
            Input::Number { min, max, step, .. } => {
                let v = value.as_f64().filter(|v| (min..=max).contains(v))?;
                Some((v / step).round() as i64)
            }
            Input::Switch => value.as_bool().map(i64::from),
            Input::Choice { options, .. } => {
                let s = value.as_str()?;
                options.iter().position(|o| *o == s).map(|i| i as i64)
            }
        }
    }

    /// The value `units` stand for, if in range.
    fn value(self, units: i64) -> Option<Value> {
        match self {
            Input::Number { min, max, step, .. } => {
                let v = units as f64 * step;
                (min..=max).contains(&v).then(|| v.into())
            }
            Input::Switch => match units {
                0 => Some(false.into()),
                1 => Some(true.into()),
                _ => None,
            },
            Input::Choice { options, .. } => usize::try_from(units)
                .ok()
                .and_then(|i| options.get(i))
                .map(|s| (*s).into()),
        }
    }

    /// What is shown until the user or the device says otherwise: Candela's
    /// default (the limiter: unknown); it never goes out by itself (section 7). The devices' own defaults are unknown
    /// (question 24).
    fn default(self) -> Value {
        match self {
            Input::Number { default, .. } => default.into(),
            Input::Switch => Value::Null,
            Input::Choice { options, default } => options[default].into(),
        }
    }
}

const fn number(min: f64, max: f64, step: f64, unit: &'static str, default: f64) -> Input {
    Input::Number {
        min,
        max,
        step,
        unit,
        default,
    }
}

const fn choice(options: &'static [&'static str], default: usize) -> Input {
    Input::Choice { options, default }
}

/// How a setting's units go out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wire {
    /// `head`, the units plus `plus`, then `tail`.
    Byte {
        head: &'static [u8],
        plus: u8,
        tail: &'static [u8],
    },
    /// `head`, then the byte the units pick from `bytes`.
    Table {
        head: &'static [u8],
        bytes: &'static [u8],
    },
    /// The Arctis 1 and 7 sidetone: 0 off (`06 35 00`), else on at that level
    /// (`06 35 01 00` vv).
    OffOrLevel,
    /// A GameHub sidetone (`head` ee ll): on 01 at level 1–10; off 00 with the
    /// level at 1, as the firmware misbehaves on level 0 (section 6).
    OnLevel { head: &'static [u8] },
    /// The Arctis 9's auto-off (`00 04 00` hh ll): the minutes as seconds,
    /// high byte first.
    Seconds,
    /// Part of the equaliser, which goes out with its preset and bands.
    Eq,
}

const fn byte(head: &'static [u8]) -> Wire {
    Wire::Byte {
        head,
        plus: 0,
        tail: &[],
    }
}

impl Wire {
    /// The message for `units`.
    fn bytes(self, units: i64) -> Option<Vec<u8>> {
        let one = |u: i64| u8::try_from(u).ok();
        Some(match self {
            Wire::Byte { head, plus, tail } => {
                let mut v = head.to_vec();
                v.push(one(units)?.checked_add(plus)?);
                v.extend_from_slice(tail);
                v
            }
            Wire::Table { head, bytes } => {
                let mut v = head.to_vec();
                v.push(*bytes.get(usize::try_from(units).ok()?)?);
                v
            }
            Wire::OffOrLevel => match one(units)? {
                0 => vec![0x06, 0x35, 0x00],
                n => vec![0x06, 0x35, 0x01, 0x00, n],
            },
            Wire::OnLevel { head } => {
                let mut v = head.to_vec();
                match one(units)? {
                    0 => v.extend_from_slice(&[0x00, 0x01]),
                    n => v.extend_from_slice(&[0x01, n]),
                }
                v
            }
            Wire::Seconds => {
                let [hi, lo] = u16::try_from(units.checked_mul(60)?).ok()?.to_be_bytes();
                vec![0x00, 0x04, 0x00, hi, lo]
            }
            Wire::Eq => return None,
        })
    }

    /// The units a reported byte stands for.
    fn units_of(self, byte: u8) -> Option<i64> {
        match self {
            Wire::Byte { plus, .. } => byte.checked_sub(plus).map(i64::from),
            Wire::Table { bytes, .. } => bytes.iter().position(|&b| b == byte).map(|i| i as i64),
            _ => None,
        }
    }

    /// The command byte the setting's message and its pushed report carry.
    fn command(self) -> Option<u8> {
        match self {
            Wire::Byte { head, .. } | Wire::Table { head, .. } | Wire::OnLevel { head } => {
                head.get(1).copied()
            }
            _ => None,
        }
    }
}

/// A reply that reports settings (sections 4.2 and 10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reply {
    /// The status (`00 B0`, `06 B0`, `01 B0`; the Arctis 9's `00 20`).
    Status,
    /// The audio settings (`00 20`, `06 20`).
    Audio,
    /// The user settings (`00 A0`).
    User,
    /// The Nova 3 Wireless's microphone (`00 52`).
    Microphone,
}

/// Where a setting is read back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Read {
    /// This byte of that reply, encoded as the setting goes out.
    At(Reply, usize),
    /// The Arctis 9's sidetone: status byte 7 on (0/1), byte 8 its level, taken
    /// to be in the units it goes out in (C0–FD; question 22).
    Arctis9Sidetone,
}

/// One setting Candela offers.
#[derive(Clone, Copy, Debug)]
struct Setting {
    key: &'static str,
    label: &'static str,
    help: &'static str,
    input: Input,
    wire: Wire,
    /// Section 6 says "yes": it works on hardware without a save.
    tested: bool,
    read: Option<Read>,
}

impl Setting {
    /// A "vendor" setting that isn't read back.
    const fn new(
        key: &'static str,
        label: &'static str,
        help: &'static str,
        input: Input,
        wire: Wire,
    ) -> Self {
        Self {
            key,
            label,
            help,
            input,
            wire,
            tested: false,
            read: None,
        }
    }

    const fn tested(mut self) -> Self {
        self.tested = true;
        self
    }

    const fn read(mut self, reply: Reply, at: usize) -> Self {
        self.read = Some(Read::At(reply, at));
        self
    }

    /// Its slot: the equaliser's preset and bands share one.
    fn slot(&self) -> &'static str {
        if self.wire == Wire::Eq { EQ } else { self.key }
    }

    /// The option the UI shows, with `value`.
    fn option(&self, value: Value) -> DeviceOption {
        let help = if self.tested {
            self.help.to_string()
        } else {
            format!("{}{UNTESTED}", self.help)
        };
        let mut o = match self.input {
            Input::Number {
                min,
                max,
                step,
                unit,
                default,
            } => DeviceOption::number(
                self.key,
                self.label,
                help,
                (min, max, step),
                unit,
                default,
                default,
            ),
            Input::Switch => DeviceOption::boolean(self.key, self.label, help, true, true),
            Input::Choice { options, default } => DeviceOption::choice(
                self.key,
                self.label,
                help,
                options,
                options[default],
                options[default],
            ),
        }
        .in_group(OPTION_GROUP_AUDIO);
        o.value = value;
        o
    }
}

/// A family's graphic equaliser (section 4.4).
#[derive(Clone, Copy, Debug)]
struct Equaliser {
    /// The band message's first bytes.
    head: &'static [u8],
    bands: usize,
    /// ± dB, in steps of 0.5 dB.
    range: f64,
    /// The byte of 0 dB: a band goes out as this + 2 × dB.
    zero: u8,
    presets: Presets,
    /// Section 6 says "yes" for the preset, for the bands.
    preset_tested: bool,
    bands_tested: bool,
    /// Where the base reports them: the preset's byte and the first band's in
    /// its audio-settings reply.
    read: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug)]
enum Presets {
    /// None: the bands always sound (Nova 4).
    None,
    /// Curves that go out as band bytes (Arctis 7+, Nova 3), in the order of
    /// [`CURVE_PRESETS`]: the device has one curve, a preset's or, with Custom,
    /// the user's bands.
    Curves(&'static [&'static [u8]]),
    /// The base's own presets, chosen by number with this message head (Nova
    /// Pro): a setting of their own. The bands fill the custom preset's slot and
    /// sound while it is chosen (section 4.4).
    Numbered(&'static [u8]),
}

impl Equaliser {
    fn names(&self) -> Option<&'static [&'static str]> {
        match self.presets {
            Presets::None => None,
            Presets::Curves(_) => Some(CURVE_PRESETS),
            Presets::Numbered(_) => Some(BASE_PRESETS),
        }
    }
}

/// The equaliser Candela offers for a family: the graphic ones whose units the
/// sources agree on (sections 4.4 and 6).
fn equaliser(audio: Audio) -> Option<Equaliser> {
    Some(match audio {
        Audio::S3 { .. } => Equaliser {
            head: &[0x00, 0x33],
            bands: 10,
            range: 12.0,
            zero: 24,
            presets: Presets::Curves(S3_CURVES),
            preset_tested: false,
            bands_tested: false,
            read: None,
        },
        Audio::S8 => Equaliser {
            head: &[0x06, 0x33],
            bands: 6,
            range: 6.0,
            zero: 20,
            presets: Presets::Curves(S8_CURVES),
            preset_tested: false,
            bands_tested: true,
            read: None,
        },
        Audio::S10 => Equaliser {
            head: &[0x00, 0x33],
            bands: 10,
            range: 12.0,
            zero: 24,
            presets: Presets::None,
            preset_tested: false,
            bands_tested: false,
            read: None,
        },
        Audio::S14 | Audio::S15 => Equaliser {
            head: &[0x06, 0x33],
            bands: 10,
            range: 10.0,
            zero: 20,
            presets: Presets::Numbered(&[0x06, 0x2E]),
            preset_tested: true,
            bands_tested: true,
            read: Some((6, 7)),
        },
        _ => return None,
    })
}

/// The settings Candela offers for a family (section 6): those marked "yes" or
/// "vendor", each with its values; nothing marked "unknown", nothing section 1
/// leaves alone. A table, one setting per line.
#[rustfmt::skip]
fn settings(audio: Audio) -> Vec<Setting> {
    use Reply::{Audio as A, Status as St, User as U};
    let n = Setting::new;
    let sidetone_steps = |head| n(SIDETONE, "Sidetone", HELP_SIDETONE, choice(SIDETONE_STEPS, 0), byte(head));
    let mic = |max: f64, head| n(MICROPHONE, "Microphone level", HELP_MIC, number(0.0, max, 1.0, "", max), byte(head));
    let mic_from_1 = |head| n(MICROPHONE, "Microphone level", HELP_MIC, number(1.0, 10.0, 1.0, "", 10.0), byte(head));
    let limiter = |head| n(LIMITER, "Volume limiter", HELP_LIMITER, Input::Switch, byte(head));
    let minutes = |max: f64, head| {
        n(AUTO_OFF, "Auto-off", HELP_AUTO_OFF, number(0.0, max, 1.0, "min", 30.0), byte(head))
    };
    let auto_off_steps =
        |head| n(AUTO_OFF, "Auto-off", HELP_AUTO_OFF_STEPS, choice(AUTO_OFF_STEPS, 5), byte(head));
    let mute_light = |min: f64, max: f64, wire| {
        n(MUTE_LIGHT, "Mute light brightness", HELP_MUTE_LIGHT, number(min, max, 1.0, "", max), wire)
    };
    let noise = |head| n(NOISE, "Noise mode", HELP_NOISE, choice(NOISE_MODES, 0), byte(head));
    let anc = |head| {
        n(ANC, "Noise cancelling strength", HELP_ANC, choice(STRENGTHS, 2), Wire::Byte { head, plus: 1, tail: &[] })
    };
    let transparency = |head| {
        n(TRANSPARENCY, "Transparency strength", HELP_TRANSPARENCY, number(1.0, 10.0, 1.0, "", 5.0), byte(head))
    };
    let mut v = match audio {
        Audio::S1 | Audio::S2 => vec![
            n(SIDETONE, "Sidetone", HELP_SIDETONE_LEVEL, number(0.0, 18.0, 1.0, "", 0.0), Wire::OffOrLevel),
            minutes(90.0, if audio == Audio::S1 { &[0x06, 0x53] } else { &[0x06, 0x51] }),
            n(MICROPHONE, "Microphone level", HELP_MIC, number(0.0, 100.0, 1.0, "", 100.0), byte(&[0x06, 0x33, 0x00])),
        ],
        Audio::S3 { sidetone, .. } => {
            let mut v = Vec::new();
            if sidetone {
                v.push(sidetone_steps(&[0x00, 0x39]));
            }
            v.extend([
                n(MICROPHONE, "Microphone level", HELP_MIC, number(1.0, 7.0, 1.0, "", 7.0), byte(&[0x00, 0x37])),
                minutes(90.0, &[0x00, 0xA3]),
                mute_light(0.0, 3.0, byte(&[0x00, 0xAE])),
            ]);
            v
        }
        Audio::S4 => vec![
            // Candela's steps 0–61 are HC's C0 (off) to FD (section 6).
            n(SIDETONE, "Sidetone", HELP_SIDETONE_LEVEL, number(0.0, 61.0, 1.0, "", 0.0), Wire::Byte {
                head: &[0x00, 0x06, 0x00],
                plus: 0xC0,
                tail: &[],
            })
            .read_sidetone(),
            n(MICROPHONE, "Microphone gain", HELP_MIC, number(0.0, 255.0, 1.0, "", 128.0), byte(&[0x00, 0x05, 0x00]))
                .read(St, 6),
            n(AUTO_OFF, "Auto-off", HELP_AUTO_OFF, number(0.0, 255.0, 1.0, "min", 30.0), Wire::Seconds),
            n(EQ_PRESET, "Equaliser preset", HELP_PRESET_SLOTS, choice(SLOT_PRESETS, 0), byte(&[0x00, 0x0B, 0x00])),
        ],
        Audio::S5 => vec![
            n(SIDETONE, "Sidetone", HELP_SIDETONE_LEVEL, number(0.0, 9.0, 1.0, "", 0.0), byte(&[0x00, 0x39, 0xAA])),
            n(AUTO_OFF, "Auto-off", HELP_AUTO_OFF, number(0.0, 120.0, 10.0, "min", 30.0), byte(&[0x00, 0x3C, 0xAA])),
            mute_light(0.0, 10.0, byte(&[0x00, 0x3E, 0xAA])),
            limiter(&[0x00, 0x27, 0xAA]),
        ],
        Audio::S8 => vec![
            sidetone_steps(&[0x06, 0x39]),
            mic_from_1(&[0x06, 0x37]),
            mute_light(0.0, 3.0, byte(&[0x06, 0xAE])),
        ],
        Audio::S9 => vec![
            n(SIDETONE, "Sidetone", HELP_SIDETONE_LEVEL, number(0.0, 10.0, 1.0, "", 0.0), byte(&[0x00, 0x39]))
                .tested()
                .read(A, 62),
            mic(15.0, &[0x00, 0x37]).tested().read(A, 61),
            limiter(&[0x00, 0x27]).tested().read(A, 63),
        ],
        Audio::S10 => vec![
            sidetone_steps(&[0x00, 0x39]),
            mic(7.0, &[0x00, 0x37]),
            limiter(&[0x00, 0x3A]),
            minutes(255.0, &[0x00, 0xA3]),
            // The two bytes after the level are fixed (section 6).
            mute_light(0.0, 3.0, Wire::Byte {
                head: &[0x00, 0xAE],
                plus: 0,
                tail: &[0x01, 0x14],
            }),
        ],
        Audio::S11 => vec![
            n(SIDETONE, "Sidetone", HELP_SIDETONE_LEVEL, number(0.0, 10.0, 1.0, "", 0.0), byte(&[0x00, 0x39]))
                .tested()
                .read(A, 62),
            mic(15.0, &[0x00, 0x37]).tested().read(A, 61),
            limiter(&[0x00, 0x27]).tested().read(A, 63),
            minutes(255.0, &[0x00, 0xA3]).tested().read(U, 1),
            // User levels 0–3 go out as 00, 01, 04, 0A; the read is on that scale.
            mute_light(0.0, 3.0, Wire::Table {
                head: &[0x00, 0xAE],
                bytes: &[0x00, 0x01, 0x04, 0x0A],
            })
            .tested()
            .read(U, 2),
        ],
        Audio::S12 { p } | Audio::S13 { p } => {
            // Only the second generation reads them back.
            let gen2 = matches!(audio, Audio::S13 { .. });
            let back = |s: Setting, reply: Reply, at: usize| if gen2 { s.read(reply, at) } else { s };
            let mut v = Vec::new();
            // The 7P's dial is its sidetone; a write does nothing there (section 6).
            if !p {
                v.push(back(sidetone_steps(&[0x00, 0x39]).tested(), A, 2));
            }
            v.extend([
                back(mic(7.0, &[0x00, 0x37]).tested(), A, 1),
                back(limiter(&[0x00, 0x3A]).tested(), A, 3),
                back(minutes(255.0, &[0x00, 0xA3]).tested(), U, 1),
                back(mute_light(0.0, 3.0, byte(&[0x00, 0xAE])).tested(), U, 2),
            ]);
            v
        }
        Audio::S14 => vec![
            sidetone_steps(&[0x06, 0x39]).tested().read(A, 18),
            mic_from_1(&[0x06, 0x37]).tested().read(A, 17),
            mute_light(1.0, 10.0, byte(&[0x06, 0xBF])).tested().read(St, 11),
            auto_off_steps(&[0x06, 0xC1]).tested().read(St, 12),
            noise(&[0x06, 0xBD]).tested().read(St, 10),
            transparency(&[0x06, 0xB9]).tested().read(St, 8),
        ],
        Audio::S15 => vec![
            sidetone_steps(&[0x06, 0x39]).tested().read(A, 18),
            mic_from_1(&[0x06, 0x37]).tested().read(A, 17),
        ],
        Audio::S16 { elite } => {
            let mut v = vec![
                n(
                    SIDETONE,
                    if elite { "Sidetone, boom microphone" } else { "Sidetone" },
                    HELP_SIDETONE_LEVEL,
                    number(0.0, 10.0, 1.0, "", 0.0),
                    Wire::OnLevel { head: &[0x01, 0x38] },
                )
                .tested(),
            ];
            if elite {
                v.push(
                    n(
                        SIDETONE_ON_EAR,
                        "Sidetone, on-ear microphone",
                        HELP_SIDETONE_LEVEL,
                        number(0.0, 10.0, 1.0, "", 0.0),
                        Wire::OnLevel { head: &[0x01, 0x39] },
                    )
                    .tested(),
                );
            }
            // The hub's audio-settings read is disputed (question 8): neither
            // sidetone nor the microphone level is read back.
            v.extend([
                mic_from_1(&[0x01, 0x37]),
                mute_light(1.0, 10.0, byte(&[0x01, 0xBF])).read(St, 11),
                auto_off_steps(&[0x01, 0xC1]).read(St, 12),
                noise(&[0x01, 0xBD]).read(St, 10),
                anc(&[0x01, 0xB8]).read(St, 16),
                transparency(&[0x01, 0xB9]).read(St, 8),
                limiter(&[0x01, 0x27]),
            ]);
            v
        }
        Audio::S17 => vec![
            // User levels 0–3 go out as 00, 03, 06, 0A.
            n(SIDETONE, "Sidetone", HELP_SIDETONE, choice(SIDETONE_STEPS, 0), Wire::Table {
                head: &[0x00, 0x39],
                bytes: &[0x00, 0x03, 0x06, 0x0A],
            }),
            noise(&[0x00, 0xBD]).read(St, 9),
            anc(&[0x00, 0xB8]).read(St, 8),
            // Low, medium, high go out as 03, 06, 0A.
            n(TRANSPARENCY, "Transparency strength", HELP_TRANSPARENCY, choice(STRENGTHS, 1), Wire::Table {
                head: &[0x00, 0xB9],
                bytes: &[0x03, 0x06, 0x0A],
            })
            .read(St, 7),
            mic_from_1(&[0x00, 0x37]),
            limiter(&[0x00, 0x27]),
            n(AUTO_OFF, "Auto-off", HELP_AUTO_OFF, number(0.0, 255.0, 1.0, "min", 30.0), byte(&[0x00, 0xC1]))
                .read(St, 11),
        ],
    };
    if let Some(eq) = equaliser(audio) {
        v.extend(eq_settings(eq));
    }
    v
}

impl Setting {
    const fn read_sidetone(mut self) -> Self {
        self.read = Some(Read::Arctis9Sidetone);
        self
    }
}

/// The equaliser's options: its preset, if it has presets, and its bands. A
/// base's preset is a byte of its own (`06 2E` pp); a curve's goes out with the
/// bands, as one curve.
fn eq_settings(eq: Equaliser) -> Vec<Setting> {
    let mut v = Vec::new();
    if let Some(names) = eq.names() {
        let wire = match eq.presets {
            Presets::Numbered(head) => byte(head),
            _ => Wire::Eq,
        };
        let mut s = Setting::new(
            EQ_PRESET,
            "Equaliser preset",
            HELP_PRESET,
            choice(names, 0),
            wire,
        );
        s.tested = eq.preset_tested;
        if let Some((preset, _)) = eq.read {
            s = s.read(Reply::Audio, preset);
        }
        v.push(s);
    }
    let help = if eq.names().is_some() {
        HELP_BAND
    } else {
        HELP_BAND_ALWAYS
    };
    for i in 0..eq.bands {
        let mut s = Setting::new(
            BANDS[i],
            BAND_LABELS[i],
            help,
            number(-eq.range, eq.range, 0.5, "dB", 0.0),
            Wire::Eq,
        );
        s.tested = eq.bands_tested;
        if let Some((_, first)) = eq.read {
            s = s.read(Reply::Audio, first + i);
        }
        v.push(s);
    }
    v
}

/// The value a reported byte stands for, if it is in range.
fn decode(s: &Setting, eq: Option<Equaliser>, byte: u8) -> Option<Value> {
    let units = match s.wire {
        // A band: 0 dB at the equaliser's zero, then half-dB steps. A curve
        // preset is never reported.
        Wire::Eq if BANDS.contains(&s.key) => i64::from(byte) - i64::from(eq?.zero),
        Wire::Eq => return None,
        wire => wire.units_of(byte)?,
    };
    s.input.value(units)
}

/// The settings a reply reports, with their values; those out of range are
/// left out (section 3: never take a value outside section 6's ranges).
fn read_backs(audio: Audio, reply: Reply, r: &[u8]) -> Vec<(&'static str, Value)> {
    let eq = equaliser(audio);
    settings(audio)
        .iter()
        .filter_map(|s| {
            let value = match s.read? {
                Read::At(from, at) if from == reply => decode(s, eq, *r.get(at)?),
                Read::Arctis9Sidetone if reply == Reply::Status => match (r.get(7), r.get(8)) {
                    (Some(0), _) => s.input.value(0),
                    (Some(1), Some(&level)) => {
                        s.wire.units_of(level).and_then(|u| s.input.value(u))
                    }
                    _ => None,
                },
                _ => None,
            }?;
            Some((s.key, value))
        })
        .collect()
}

/// A 0/1 byte: off or on; other values aren't understood.
fn flag(b: Option<u8>) -> Option<bool> {
    match b? {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Replies (section 4.2).

/// What a status reply says beyond the battery.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Status {
    pub power: Option<Power>,
    /// The headset is connected.
    pub here: bool,
    /// ChatMix, game and chat, in percent.
    pub chatmix: Option<(u8, u8)>,
    pub muted: Option<bool>,
    /// The base's charging slot, in percent.
    pub spare: Option<u8>,
    /// The settings it reports.
    pub read: Vec<(&'static str, Value)>,
}

/// What a status reply says (section 4.2); `None` when `r` is not the reply.
/// The Arctis 7's and Arctis Pro Wireless's status takes several reads, done in
/// [`SteelSeries::headset_status`]; the wired ones have none.
pub(super) fn status(audio: Audio, line: Line, r: &[u8]) -> Option<Status> {
    let at = |i: usize| r.get(i).copied();
    let mut s = Status::default();
    match audio {
        Audio::S1 => {
            let power = protocol::h1(r)?;
            s.here = power != Power::Off;
            s.power = Some(power);
            if s.here {
                // Byte 4, from the vendor model (section 4.2).
                s.muted = flag(at(4));
            }
        }
        Audio::S4 => match at(0)? {
            // No status, or a stale one: the headset is off.
            0x55 | 0x03 => s.power = Some(Power::Off),
            0xAA if r.len() >= 5 => {
                s.here = r[1] == 0x01;
                if s.here {
                    s.power = protocol::h3(r);
                    s.muted = flag(at(5));
                    s.chatmix = arctis_9_chatmix(at(9), at(10));
                    s.read = read_backs(audio, Reply::Status, r);
                } else {
                    s.power = Some(Power::Off);
                }
            }
            _ => return None,
        },
        Audio::S14 | Audio::S16 { .. } => {
            let s14 = audio == Audio::S14;
            let head = if s14 { [0x06, 0xB0] } else { [0x01, 0xB0] };
            if r.len() < 16 || r[..2] != head {
                return None;
            }
            // A state byte Candela doesn't know leaves the battery unknown.
            s.power = if s14 {
                protocol::h8(r)
            } else {
                protocol::h9(r)
            };
            s.here = r[14] == 0x08;
            s.spare = Some(if s14 {
                protocol::eighths(r[7]) as u8
            } else {
                r[7].min(100)
            });
            if s.here {
                s.muted = flag(at(9));
            }
            // The base's own copy, also with the headset off (section 3).
            s.read = read_backs(audio, Reply::Status, r);
        }
        Audio::S2 | Audio::S5 | Audio::S8 | Audio::S15 => return None,
        _ => {
            if at(0)? != 0xB0 {
                return None;
            }
            s.power = Some(match line {
                Line::H5 { quarters } => protocol::h5(r, quarters)?,
                Line::H6 => protocol::h6(r)?,
                Line::H7 => protocol::h7(r)?,
                Line::H10 => protocol::h10(r)?,
                _ => return None,
            });
            s.here = if audio == Audio::S17 {
                // Either bud out of the case and linked.
                at(3) == Some(0x03) || at(4) == Some(0x03)
            } else {
                at(1) == Some(0x03)
            };
            if s.here {
                s.chatmix =
                    chatmix_at(audio).and_then(|i| Some((at(i)?.min(100), at(i + 1)?.min(100))));
                if matches!(audio, Audio::S13 { .. }) {
                    s.muted = flag(at(9));
                }
                s.read = read_backs(audio, Reply::Status, r);
            }
        }
    }
    Some(s)
}

/// The Arctis 9's ChatMix bytes 0–19 hex, × 4 in percent; their order is
/// disputed (question 9).
fn arctis_9_chatmix(a: Option<u8>, b: Option<u8>) -> Option<(u8, u8)> {
    let side = |v: Option<u8>| v.filter(|&v| v <= 0x19).map(|v| v * 4);
    Some((side(a)?, side(b)?))
}

/// One side of the Arctis 7's ChatMix (section 4.2): 00 or BF–FF, FF the
/// middle; HC's mapping, clamped, with 00 as 100 %.
fn arctis_7_side(b: u8) -> u8 {
    if b == 0 {
        100
    } else {
        (u32::from(b.saturating_sub(0xBF)) * 100 / 0x40).min(100) as u8
    }
}

/// The Arctis 7's ChatMix reply (`06 24`, G22).
pub(super) fn arctis_7_chatmix(r: &[u8]) -> Option<(u8, u8)> {
    match r {
        [0x06, 0x24, game, chat, ..] => Some((arctis_7_side(*game), arctis_7_side(*chat))),
        _ => None,
    }
}

/// The Arctis 7's microphone reply (`06 30`): byte 2 the mute, its values not
/// described (0 not muted, 1 muted assumed; question 21).
pub(super) fn arctis_7_muted(r: &[u8]) -> Option<Option<bool>> {
    match r {
        [0x06, 0x30, m, ..] => Some(flag(Some(*m))),
        _ => None,
    }
}

/// The settings reads of a family (section 7, open step 4): request, length,
/// reply. The Nova 3 Wireless's user settings (`00 A0`) aren't read: of them it
/// reports only the auto-off, which Candela doesn't offer there; nor are the
/// Sonar icon reads (`06 80`, `01 80`), as Candela leaves software ChatMix alone,
/// nor the Arctis Pro Wireless's read-all (`00 12 AA`), whose reply can't be told
/// from another report (question 28).
fn settings_reads(audio: Audio) -> &'static [([u8; 2], usize, Reply)] {
    match audio {
        Audio::S9 => &[
            ([0x00, 0x20], 65, Reply::Audio),
            ([0x00, 0x52], 65, Reply::Microphone),
        ],
        Audio::S11 | Audio::S13 { .. } => &[
            ([0x00, 0x20], 65, Reply::Audio),
            ([0x00, 0xA0], 65, Reply::User),
        ],
        Audio::S14 | Audio::S15 => &[([0x06, 0x20], 64, Reply::Audio)],
        _ => &[],
    }
}

// ---------------------------------------------------------------------------
// The state.

/// Whether the headset is there (section 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Presence {
    /// Not read yet: the open waits for the firmware to start (section 7).
    Unknown,
    /// Connected: settings go out.
    Here,
    /// Off or out of range: settings wait for it.
    Away,
    /// Its link came back: the status is read from `next` on, up to [`PROBES`]
    /// times, until it says connected (section 7).
    Coming { next: Instant, tries: u8 },
}

/// What a pushed report says that is not a setting.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Pushed {
    /// The headset's link: connected or not.
    pub link: Option<bool>,
    /// A base's power report (`07 B7`).
    pub power: Option<Power>,
    /// A dongle's battery level, in percent (`B7`).
    pub level: Option<u32>,
    /// A dongle's charging state (`BB`).
    pub charging: Option<bool>,
}

/// A headset's settings and what it reports.
pub(super) struct Headset {
    pub audio: Audio,
    /// Whether its settings are offered: not on a device a rule opened.
    offered: bool,
    /// The user's values: the only ones that go out.
    wanted: BTreeMap<&'static str, Value>,
    /// What the device last reported.
    read: BTreeMap<&'static str, Value>,
    /// Slots whose wanted value hasn't gone out yet.
    dirty: BTreeSet<&'static str>,
    /// When each slot last went out.
    sent_at: BTreeMap<&'static str, Instant>,
    pub presence: Presence,
    /// When the open may run: its firmware is still starting before (section 7).
    pub open_at: Instant,
    pub opened: bool,
    /// The headset is back: the user's values go out again.
    resend: bool,
    last_resend: Option<Instant>,
    /// Stopped since it last started: the service stops and starts a device
    /// when the PC wakes.
    pub stopped: bool,
    chatmix: Option<(u8, u8)>,
    muted: Option<bool>,
    spare: Option<u8>,
}

impl Headset {
    /// `settings` off (a device a rule opened): none offered, none taken.
    pub(super) fn new(audio: Audio, open_at: Instant, settings: bool) -> Self {
        Self {
            audio,
            offered: settings,
            wanted: BTreeMap::new(),
            read: BTreeMap::new(),
            dirty: BTreeSet::new(),
            sent_at: BTreeMap::new(),
            presence: Presence::Unknown,
            open_at,
            opened: false,
            resend: false,
            last_resend: None,
            stopped: false,
            chatmix: None,
            muted: None,
            spare: None,
        }
    }

    fn settings(&self) -> Vec<Setting> {
        if self.offered { settings(self.audio) } else { Vec::new() }
    }

    fn setting(&self, key: &str) -> Option<Setting> {
        self.settings().into_iter().find(|s| s.key == key)
    }

    /// The value an option shows: the user's; else what the device reported,
    /// else Candela's default (`null` for the limiter). With the headset away the device's values are
    /// unknown (`null`), except a base's own copy.
    fn value(&self, s: &Setting) -> Value {
        if let Some(v) = self.wanted.get(s.key) {
            return v.clone();
        }
        if self.presence == Presence::Away && !base(self.audio) {
            return Value::Null;
        }
        self.read
            .get(s.key)
            .cloned()
            .unwrap_or_else(|| s.input.default())
    }

    pub(super) fn options(&self) -> Vec<DeviceOption> {
        self.settings()
            .iter()
            .map(|s| s.option(self.value(s)))
            .collect()
    }

    /// Takes the user's value: checked against section 6's range, snapped to
    /// its steps, kept for its slot to go out. Nothing the user didn't choose
    /// comes with it: a band doesn't pick the custom preset (section 6's custom
    /// equaliser is that preset, which the user chooses, and its bands, G12).
    /// A curve equaliser's band while Custom isn't chosen is only kept: the
    /// curve that sounds is the preset's, and it goes out once Custom is.
    pub(super) fn want(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let s = self
            .setting(key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let checked = s.option(Value::Null).check(value)?;
        let snapped = s
            .input
            .units(&checked)
            .and_then(|u| s.input.value(u))
            .ok_or_else(|| DeviceError::Unsupported(format!("invalid value {value} for {key}")))?;
        self.wanted.insert(s.key, snapped);
        let silent = BANDS.contains(&s.key)
            && equaliser(self.audio).is_some_and(|eq| {
                matches!(eq.presets, Presets::Curves(_)) && self.preset(eq) != Some(CUSTOM)
            });
        if !silent {
            self.dirty.insert(s.slot());
        }
        Ok(())
    }

    /// The preset the user chose, by its place in the equaliser's list.
    fn preset(&self, eq: Equaliser) -> Option<usize> {
        let name = self.wanted.get(EQ_PRESET)?.as_str()?;
        eq.names()?.iter().position(|n| *n == name)
    }

    /// The slots due to go out: changed, and not sent in the last 100 ms. In
    /// section 6's order, so a noise mode goes before its strength (G11, G16).
    pub(super) fn due(&self, now: Instant) -> Vec<(&'static str, Vec<Message>)> {
        let mut slots: Vec<&'static str> = Vec::new();
        for s in self.settings() {
            let slot = s.slot();
            if self.dirty.contains(slot) && !slots.contains(&slot) {
                slots.push(slot);
            }
        }
        slots
            .into_iter()
            .filter(|slot| {
                self.sent_at
                    .get(slot)
                    .is_none_or(|&t| now.saturating_duration_since(t) >= SLIDER_GAP)
            })
            .map(|slot| (slot, self.messages(slot)))
            .collect()
    }

    /// A slot went out.
    pub(super) fn sent(&mut self, slot: &'static str, now: Instant) {
        self.dirty.remove(slot);
        self.sent_at.insert(slot, now);
    }

    /// The messages that set a slot to the user's value: none when the user
    /// hasn't set it.
    fn messages(&self, slot: &str) -> Vec<Message> {
        if slot == EQ {
            return self.eq_messages();
        }
        let Some(s) = self.setting(slot) else {
            return Vec::new();
        };
        let Some(value) = self.wanted.get(s.key) else {
            return Vec::new();
        };
        s.input
            .units(value)
            .and_then(|u| s.wire.bytes(u))
            .map(|b| vec![Message::output(&b, request_len(self.audio))])
            .unwrap_or_default()
    }

    /// The equaliser's band message (section 4.4), only from what the user
    /// chose. The Arctis 7+'s and Nova 3's presets are curves sent as band
    /// bytes, and with Custom the user's bands go out instead (nothing before a
    /// band is set). Elsewhere the bands go out once the user changed one: the
    /// Nova 4's always sound, a base's fill its custom slot (its preset is a
    /// setting of its own, `06 2E 04` before the bands in G12). The band message
    /// carries every band: those the user didn't change go out as the device
    /// reported them, or at the 0 dB the options show where it reports nothing.
    fn eq_messages(&self) -> Vec<Message> {
        let Some(eq) = equaliser(self.audio) else {
            return Vec::new();
        };
        let len = request_len(self.audio);
        let any_band = BANDS[..eq.bands]
            .iter()
            .any(|k| self.wanted.contains_key(k));
        let bands = || {
            if any_band {
                self.band_message(eq, len)
            } else {
                None
            }
        };
        let message = match (eq.presets, self.preset(eq)) {
            (Presets::Curves(_), Some(CUSTOM)) => bands(),
            (Presets::Curves(curves), Some(p)) => curves.get(p).map(|curve| {
                let mut v = eq.head.to_vec();
                v.extend_from_slice(curve);
                Message::output(&v, len)
            }),
            (Presets::Curves(_), None) => None,
            (Presets::None | Presets::Numbered(_), _) => bands(),
        };
        message.into_iter().collect()
    }

    fn band_message(&self, eq: Equaliser, len: usize) -> Option<Message> {
        let mut v = eq.head.to_vec();
        for key in &BANDS[..eq.bands] {
            let db = self
                .wanted
                .get(key)
                .or_else(|| self.read.get(key))
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let b = i64::from(eq.zero) + (db * 2.0).round() as i64;
            v.push(u8::try_from(b).ok()?);
        }
        Some(Message::output(&v, len))
    }

    /// The headset answers again: the user's values go out once more.
    pub(super) fn arrived(&mut self) {
        self.presence = Presence::Here;
        self.resend = true;
    }

    /// The headset is off or out of range: what it reported is gone with it.
    pub(super) fn gone(&mut self) {
        if wired(self.audio) {
            return;
        }
        self.presence = Presence::Away;
        self.chatmix = None;
        self.muted = None;
    }

    /// Its link went down or came up (a pushed report, or a status read).
    pub(super) fn link(&mut self, up: bool, now: Instant) {
        if up {
            if self.presence == Presence::Away {
                self.presence = Presence::Coming {
                    next: now + LINK_SETTLE,
                    tries: 0,
                };
            }
        } else if self.presence != Presence::Unknown {
            self.gone();
        }
    }

    /// Once the headset is back, marks every slot the user set to go out
    /// again, at most once every 5 s (section 7).
    pub(super) fn resend_due(&mut self, now: Instant) {
        if !self.resend || self.presence != Presence::Here {
            return;
        }
        if self
            .last_resend
            .is_some_and(|t| now.saturating_duration_since(t) < RESEND_EVERY)
        {
            return;
        }
        self.resend = false;
        self.last_resend = Some(now);
        for s in self.settings() {
            if self.wanted.contains_key(s.key) {
                self.dirty.insert(s.slot());
                self.sent_at.remove(s.slot());
            }
        }
    }

    /// Takes what a status read says (the presence is the caller's).
    pub(super) fn take(&mut self, s: &Status) {
        for (key, value) in &s.read {
            self.read.insert(key, value.clone());
        }
        if let Some(spare) = s.spare {
            self.spare = Some(spare);
        }
        if s.here {
            if let Some(c) = s.chatmix {
                self.chatmix = Some(c);
            }
            if let Some(m) = s.muted {
                self.muted = Some(m);
            }
        }
    }

    /// Takes a settings reply (section 7, open step 4).
    pub(super) fn take_reply(&mut self, reply: Reply, r: &[u8]) {
        for (key, value) in read_backs(self.audio, reply, r) {
            self.read.insert(key, value);
        }
        match reply {
            Reply::Microphone => {
                if let Some(m) = flag(r.get(2).copied()) {
                    self.muted = Some(m);
                }
            }
            // The Nova Pro's ChatMix bytes (section 10; question 27).
            Reply::Audio if base(self.audio) && self.presence == Presence::Here => {
                if let (Some(&game), Some(&chat)) = (r.get(20), r.get(21)) {
                    self.chatmix = Some((game.min(100), chat.min(100)));
                }
            }
            _ => {}
        }
    }

    /// A pushed report (section 4.3), as hidapi returns it: the settings it
    /// changes are taken here; the rest is returned.
    pub(super) fn push(&mut self, line: Line, r: &[u8], now: Instant) -> Pushed {
        let mut out = Pushed::default();
        let audio = self.audio;
        if !pushes(audio) {
            return out;
        }
        // The bases' pushed reports have id 07; the dongles' start with the
        // command.
        let numbered = base(audio);
        let (command, v) = match (numbered, r) {
            (true, [0x07, c, rest @ ..]) | (false, [c, rest @ ..]) => (*c, rest),
            _ => return out,
        };
        let at = |i: usize| v.get(i).copied();
        match command {
            0x45 => {
                if (numbered || chatmix_at(audio).is_some())
                    && self.presence == Presence::Here
                    && let (Some(game), Some(chat)) = (at(0), at(1))
                {
                    self.chatmix = Some((game.min(100), chat.min(100)));
                }
            }
            0xB9 if !numbered && audio != Audio::S17 => out.link = at(0).map(|l| l == 0x03),
            // The buds' links in bytes 3 and 4.
            0xB5 if audio == Audio::S17 => {
                out.link = Some(at(2) == Some(0x03) || at(3) == Some(0x03));
            }
            // Byte 4 the radio link, as status byte 14.
            0xB5 if numbered => out.link = at(2).map(|l| l == 0x08),
            0xB7 if numbered => {
                let (Some(level), Some(spare), Some(state)) = (at(0), at(1), at(2)) else {
                    return out;
                };
                let scale = |b: u8| {
                    if audio == Audio::S14 {
                        protocol::eighths(b)
                    } else {
                        u32::from(b).min(100)
                    }
                };
                out.power = protocol::station(state, scale(level));
                self.spare = Some(scale(spare) as u8);
                // Off, or on its battery; on the cable it may be either.
                out.link = match state {
                    0x01 => Some(false),
                    0x08 => Some(true),
                    _ => None,
                };
            }
            0xB7 if battery_pushes(audio) => {
                out.level = at(0).map(|l| match line {
                    Line::H5 { quarters: false } => u32::from(l),
                    _ => u32::from(l.min(4)) * 25,
                });
            }
            // The microphone's mute: the bases' 07 BB, the GameBuds' BB (byte 1,
            // a guess: question 21).
            0xBB if numbered || audio == Audio::S17 => {
                if let Some(m) = flag(at(0)) {
                    self.muted = Some(m);
                }
            }
            0xBB if battery_pushes(audio) => {
                out.charging = at(0).map(|c| match line {
                    Line::H7 => c == 0x01,
                    _ => matches!(c, 0x01 | 0x02),
                });
            }
            0x52 if matches!(audio, Audio::S9 | Audio::S13 { .. }) => {
                if let Some(m) = flag(at(1)) {
                    self.muted = Some(m);
                }
            }
            // Gain or volume limiter, disputed (section 4.3): not taken.
            0x27 if numbered => {}
            0x31 if numbered => {
                // One custom band: its number 0–9, its value 0–40.
                if let (Some(band), Some(value)) = (at(0), at(1))
                    && let Some(key) = BANDS.get(usize::from(band))
                    && let Some(s) = self.setting(key)
                    && let Some(value) = decode(&s, equaliser(audio), value)
                {
                    self.take_pushed(s, value, now);
                }
            }
            c if numbered || setting_pushes(audio) => self.pushed_setting(c, v, now),
            _ => {}
        }
        out
    }

    /// A setting changed on the headset or base (section 4.3), a base's preset
    /// (`07 2E`) included.
    fn pushed_setting(&mut self, command: u8, v: &[u8], now: Instant) {
        let eq = equaliser(self.audio);
        let Some(s) = self
            .settings()
            .into_iter()
            .find(|s| s.wire.command() == Some(command))
        else {
            return;
        };
        let value = match s.wire {
            Wire::OnLevel { .. } => match (v.first(), v.get(1)) {
                (Some(0), _) => s.input.value(0),
                (Some(1), Some(&level)) if (1..=10).contains(&level) => {
                    s.input.value(i64::from(level))
                }
                _ => None,
            },
            _ => v.first().and_then(|&b| decode(&s, eq, b)),
        };
        if let Some(value) = value {
            self.take_pushed(s, value, now);
        }
    }

    /// Shows a pushed value. A change made on the headset or base becomes the
    /// user's value, so Candela doesn't send its own back over it (section 12);
    /// not while the user's own change waits to go out, nor right after Candela
    /// sent it (its echo, or a slider's older step).
    fn take_pushed(&mut self, s: Setting, value: Value, now: Instant) {
        let slot = s.slot();
        let echo = self
            .sent_at
            .get(slot)
            .is_some_and(|&t| now.saturating_duration_since(t) < ECHO);
        if self.wanted.contains_key(s.key) && !self.dirty.contains(slot) && !echo {
            self.wanted.insert(s.key, value.clone());
        }
        self.read.insert(s.key, value);
    }

    /// ChatMix and the microphone's mute while the headset is there, and a
    /// base's spare battery (section 10). Ids start with the device's.
    pub(super) fn sensors(&self, id: &str, hardware: &str) -> Vec<SensorReading> {
        let reading = |suffix: &str, label: &str, value: f64, unit: &str| {
            SensorReading::new(
                format!("{id}/{suffix}"),
                hardware,
                SensorKind::Other,
                label,
                value,
            )
            .with_unit(unit)
        };
        let mut v = Vec::new();
        if self.presence == Presence::Here {
            if let Some((a, b)) = self.chatmix {
                let names = if self.audio == Audio::S4 {
                    // The order is disputed (question 9).
                    [("chatmix_1", "ChatMix 1"), ("chatmix_2", "ChatMix 2")]
                } else {
                    [
                        ("chatmix_game", "ChatMix game"),
                        ("chatmix_chat", "ChatMix chat"),
                    ]
                };
                for ((suffix, label), value) in names.into_iter().zip([a, b]) {
                    v.push(reading(suffix, label, f64::from(value), "%"));
                }
            }
            if let Some(m) = self.muted {
                v.push(reading(
                    "mic_muted",
                    "Microphone muted",
                    f64::from(u8::from(m)),
                    "",
                ));
            }
        }
        if let Some(spare) = self.spare {
            v.push(reading(
                "spare_battery",
                "Spare battery",
                f64::from(spare),
                "%",
            ));
        }
        v
    }
}

// ---------------------------------------------------------------------------
// The I/O.

impl<I: HidIo> SteelSeries<I> {
    fn audio(&self) -> Option<Audio> {
        self.headset.as_ref().map(|h| h.audio)
    }

    /// Sends `msg` once and reads until a report `accept` takes, skipping the
    /// others (decoded as pushed reports) within one deadline (section 8): no
    /// answer counts as the headset being off. On a base with a screen, nothing of
    /// the screen's goes out meanwhile.
    fn exchange<T>(
        &mut self,
        msg: &Message,
        accept: impl FnMut(&[u8]) -> Option<T>,
    ) -> DeviceResult<Option<T>> {
        self.port.hold();
        let reply = self.exchange_held(msg, accept);
        self.port.release();
        reply
    }

    fn exchange_held<T>(
        &mut self,
        msg: &Message,
        mut accept: impl FnMut(&[u8]) -> Option<T>,
    ) -> DeviceResult<Option<T>> {
        self.port.send(msg, self.permits)?;
        let deadline = self.timing.deadline;
        let start = Instant::now();
        let mut buf = vec![0u8; READ_LEN];
        for _ in 0..MAX_REPORTS {
            let left = deadline.saturating_sub(start.elapsed());
            let n = match self
                .port
                .io
                .read_timeout(&mut buf, millis(left))
                .map_err(classify)
            {
                Ok(n) => n.min(buf.len()),
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e),
            };
            if let Some(t) = accept(&buf[..n]) {
                return Ok(Some(t));
            }
            self.pushed(&buf[..n]);
            if !deadline.is_zero() && start.elapsed() >= deadline {
                break;
            }
        }
        Ok(None)
    }

    /// Reads the status (section 4.2). `None`: no answer. The battery and
    /// connection reads go out exactly as the driver sent them before it changed
    /// settings (`steelseries.md` section 13, G30–G35); the Arctis 7's ChatMix and
    /// microphone reads, new here, in section 3's 31 bytes.
    pub(super) fn headset_status(&mut self) -> DeviceResult<Option<Status>> {
        let Some(audio) = self.audio() else {
            return Ok(None);
        };
        let line = self.model.line;
        let req = protocol::headset;
        let off = || Status {
            power: Some(Power::Off),
            ..Status::default()
        };
        Ok(match audio {
            Audio::S8 | Audio::S15 => Some(Status {
                here: true,
                ..Status::default()
            }),
            Audio::S2 => match self.exchange(&req([0x06, 0x14], 2), protocol::h2_connected)? {
                None => None,
                Some(false) => Some(off()),
                Some(true) => {
                    let power = self.exchange(&req([0x06, 0x18], 2), protocol::h2_level)?;
                    let chatmix = self.exchange(&req([0x06, 0x24], 31), arctis_7_chatmix)?;
                    let muted = self
                        .exchange(&req([0x06, 0x30], 31), arctis_7_muted)?
                        .flatten();
                    Some(Status {
                        power,
                        here: true,
                        chatmix,
                        muted,
                        ..Status::default()
                    })
                }
            },
            // The replies don't repeat the command (section 5).
            Audio::S5 => match self.exchange(&req([0x41, 0xAA], 31), protocol::h4_on)? {
                None => None,
                Some(false) => Some(off()),
                Some(true) => {
                    let power = self.exchange(&req([0x40, 0xAA], 31), protocol::h4_level)?;
                    Some(Status {
                        power,
                        here: true,
                        ..Status::default()
                    })
                }
            },
            _ => match protocol::status_read(line) {
                Some(msg) => self.exchange(&msg, |r| status(audio, line, r))?,
                None => None,
            },
        })
    }

    /// The settings reads of section 7, while the headset is there.
    fn headset_reads(&mut self) -> DeviceResult<()> {
        let Some(audio) = self.audio() else {
            return Ok(());
        };
        for &(request, len, reply) in settings_reads(audio) {
            // Replies start with the request's id and command, or with the
            // command where there is no id (section 5).
            let head: &[u8] = if request[0] == 0 {
                &request[1..]
            } else {
                &request
            };
            let msg = protocol::headset(request, len);
            if let Some(r) = self.exchange(&msg, |r| r.starts_with(head).then(|| r.to_vec()))?
                && let Some(h) = &mut self.headset
            {
                h.take_reply(reply, &r);
            }
        }
        Ok(())
    }

    /// The battery a status read says, or nothing without one.
    fn take_power(&mut self, status: Option<&Status>) {
        self.battery = match status.and_then(|s| s.power) {
            Some(Power::Level(b)) => Some(b),
            _ => None,
        };
    }

    /// The open (section 7): the status, then the settings reads and the
    /// user's values if the headset is there (those set before the open).
    pub(super) fn headset_open(&mut self) -> DeviceResult<()> {
        if let Some(h) = &mut self.headset {
            h.opened = true;
        }
        self.headset_poll(true)?;
        let now = self.clock.now();
        if let Some(h) = &mut self.headset {
            h.resend_due(now);
        }
        self.flush()
    }

    /// How often the status is read.
    fn poll_every(&self) -> Duration {
        match &self.headset {
            Some(h) if !pushes(h.audio) && !wired(h.audio) && !h.wanted.is_empty() => POLL_EVERY,
            _ => BATTERY_EVERY,
        }
    }

    /// Reads the status; `reads`: the settings too, if the headset is there.
    fn headset_poll(&mut self, reads: bool) -> DeviceResult<()> {
        let now = self.clock.now();
        self.next_battery = Some(now + self.poll_every());
        let status = self.headset_status()?;
        self.take_power(status.as_ref());
        let here = status.as_ref().is_some_and(|s| s.here);
        let Some(h) = &mut self.headset else {
            return Ok(());
        };
        if let Some(s) = &status {
            h.take(s);
        }
        match (h.presence, here) {
            (Presence::Unknown, true) => {
                h.arrived();
                self.headset_reads()
            }
            (Presence::Here, true) if reads => self.headset_reads(),
            // Back since the last read: wait for it to settle (section 7).
            (Presence::Away, true) => {
                h.link(true, now);
                Ok(())
            }
            (_, false) => {
                h.gone();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// A headset coming back: one more status read (section 7).
    fn probe(&mut self) -> DeviceResult<()> {
        let status = self.headset_status()?;
        self.take_power(status.as_ref());
        let now = self.clock.now();
        let Some(h) = &mut self.headset else {
            return Ok(());
        };
        if let Some(s) = &status {
            h.take(s);
        }
        if status.as_ref().is_some_and(|s| s.here) {
            h.arrived();
            return self.headset_reads();
        }
        let Presence::Coming { tries, .. } = h.presence else {
            return Ok(());
        };
        let tries = tries + 1;
        match retry_gap(h.audio) {
            Some(gap) if tries < PROBES => {
                h.presence = Presence::Coming {
                    next: now + gap,
                    tries,
                }
            }
            _ => h.gone(),
        }
        Ok(())
    }

    /// Takes a report the headset sent on its own.
    fn pushed(&mut self, r: &[u8]) {
        let now = self.clock.now();
        let line = self.model.line;
        let Some(h) = &mut self.headset else {
            return;
        };
        let p = h.push(line, r, now);
        if let Some(up) = p.link {
            h.link(up, now);
            if !up {
                self.battery = None;
            }
        }
        if let Some(power) = p.power {
            self.battery = match power {
                Power::Level(b) => Some(b),
                Power::Off => None,
            };
        }
        if let Some(percent) = p.level {
            self.battery = Some(Battery {
                percent: percent.min(100) as u8,
                charging: self.battery.is_some_and(|b| b.charging),
            });
        }
        if let (Some(charging), Some(b)) = (p.charging, &mut self.battery) {
            b.charging = charging;
        }
    }

    /// Reads what the headset pushed since the last look, without waiting: from
    /// its push collection and from the request handle (section 3).
    fn drain(&mut self) -> DeviceResult<()> {
        if !self.audio().is_some_and(pushes) {
            return Ok(());
        }
        let mut buf = vec![0u8; READ_LEN];
        for _ in 0..MAX_REPORTS {
            let Some(listener) = self.listener.as_mut() else {
                break;
            };
            match listener.read_timeout(&mut buf, 0).map_err(classify) {
                Ok(n) => {
                    let n = n.min(buf.len());
                    self.pushed(&buf[..n]);
                }
                Err(DeviceError::Timeout) => break,
                Err(e) => {
                    tracing::info!(
                        "{}: its push collection failed ({e}); the status is read every minute instead",
                        self.info.name
                    );
                    self.listener = None;
                    break;
                }
            }
        }
        for _ in 0..MAX_REPORTS {
            match self.port.io.read_timeout(&mut buf, 0).map_err(classify) {
                Ok(n) => {
                    let n = n.min(buf.len());
                    self.pushed(&buf[..n]);
                }
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Sends the slots that are due, while the headset is there. A slot counts
    /// as sent before it goes out: a write that fails (or that the allow-list
    /// refuses) is reported once, not tried again at every tick; the value goes
    /// out again when the headset next comes back.
    fn flush(&mut self) -> DeviceResult<()> {
        let now = self.clock.now();
        let due = match &mut self.headset {
            Some(h) if h.presence == Presence::Here => {
                let due = h.due(now);
                for (slot, _) in &due {
                    h.sent(slot, now);
                }
                due
            }
            _ => return Ok(()),
        };
        for msg in due.iter().flat_map(|(_, messages)| messages) {
            self.port.send(msg, self.permits)?;
        }
        Ok(())
    }

    /// The headset's timers: the open once its firmware has started, what it
    /// pushed, a reconnect, the regular status read, and the values due.
    pub(super) fn headset_tick(&mut self) -> DeviceResult<()> {
        let now = self.clock.now();
        let Some(h) = &self.headset else {
            return Ok(());
        };
        if !h.opened {
            if now < h.open_at {
                return Ok(());
            }
            self.headset_open()?;
        }
        self.drain()?;
        if let Some(Presence::Coming { next, .. }) = self.headset.as_ref().map(|h| h.presence)
            && now >= next
        {
            self.probe()?;
        }
        if self.model.line.has_battery() && self.next_battery.is_none_or(|t| now >= t) {
            self.headset_poll(false)?;
        }
        if let Some(h) = &mut self.headset {
            h.resend_due(now);
        }
        self.flush()
    }

    /// [`candela_core::Device::start`]. After a stop (the service stops and
    /// starts a device when the PC wakes) the headset may have lost what it was
    /// sent: as after a reconnect, its status is read again in 1.5 s, and the
    /// user's values go out once it answers (section 7, "Sleep and wake of the
    /// PC"). Nothing goes out here. The Omni's ChatMix pair, which section 7
    /// sends again after a wake, never goes out: Candela leaves software
    /// ChatMix alone.
    pub(super) fn headset_start(&mut self) {
        let now = self.clock.now();
        if let Some(h) = &mut self.headset
            && std::mem::take(&mut h.stopped)
            && h.opened
        {
            h.presence = Presence::Coming {
                next: now + LINK_SETTLE,
                tries: 0,
            };
        }
    }

    /// [`candela_core::Device::refresh`]: the status and settings read again.
    pub(super) fn headset_refresh(&mut self) -> DeviceResult<()> {
        let Some(h) = &self.headset else {
            return Ok(());
        };
        if !h.opened {
            return if self.clock.now() >= h.open_at {
                self.headset_open()
            } else {
                Ok(())
            };
        }
        self.headset_poll(true)?;
        if let Some(h) = &mut self.headset {
            h.resend_due(self.clock.now());
        }
        self.flush()
    }

    /// [`candela_core::Device::set_option`]: kept, and sent while the headset is
    /// there.
    pub(super) fn headset_set(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let Some(h) = &mut self.headset else {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        };
        h.want(key, value)?;
        match h.presence {
            Presence::Here => self.flush(),
            Presence::Away => Err(DeviceError::Protocol(AWAY.into())),
            Presence::Unknown | Presence::Coming { .. } => Ok(()),
        }
    }
}

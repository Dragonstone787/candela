//! The A50 base station's messages: every request Candela may send, the replies,
//! and the allow-list in front of the only write.
//!
//! Ported from eh-fifty (<https://github.com/tdryer/eh-fifty>, commit
//! 57066cc9f6ae2d2d7277a65d5f946d8044c4bf58, MIT, Copyright (c) 2022 Tom Dryer;
//! the licence is in the module docs of [`super`]): `eh_fifty.py`
//! (`Device._request` and the getters and setters Candela uses, `_CommandType`,
//! `_ResponseStatus`, `NoiseGateMode`, `SliderType`, `_parse_image_header` and the
//! limits `_EQ_PRESETS`, `_EQ_PRESET_BANDS` and `_DB_OFFSET`) and the protocol
//! section of its `README.md`, rewritten in Rust in Candela's shape: one
//! [`Request`] per message Candela sends, and [`allowed`] checked right before
//! every write. The tests take two of eh-fifty's test vectors from
//! `test_eh_fifty.py`: a headset's image header and an error reply's first bytes.
//!
//! # Messages
//!
//! A request is `02`, its type, and, when it carries a payload, the payload's
//! length and the payload. A reply is `02`, a status (`00` nothing, `01` error,
//! `02` done), the length of what follows (more than the report holds is cut to
//! the report) and that many bytes. An error carries four bytes nobody knows the
//! meaning of, then a message ending in `00`; `HID_ERROR_SLAVE_NO_SLAVE` means the
//! request needs the headset, which is off or out of range and not docked.
//!
//! | Request | Reply |
//! |---|---|
//! | `02 03`: the base station's information | its firmware image header: USB ids at 4 and 6 (u16 LE), build time at 8 (year u16 LE, month, day, hour, minute, second); firmware major at 21 (u32 LE) |
//! | `02 55`: base firmware minor | the minor at 0 |
//! | `02 54`: headset status | bit 0 docked, bit 1 on |
//! | `02 62 02 s v`: slider `s` (4 microphone, 5 sidetone) to `v` % | `62 s` |
//! | `02 64 01 m`: noise gate `m` (0 streaming, 1 night, 2 home, 3 tournament) | `m` |
//! | `02 67 01 p`: active EQ preset `p` (1 to 3) | `67 p` |
//! | `02 68 01 s`: slider `s` | `68 s active saved` |
//! | `02 69 01 p`: preset `p`'s gains | `69 p`, five active gains, five saved, each dB + 12 |
//! | `02 6A`: noise gate | `6A active saved` |
//! | `02 6C`: active EQ preset | the preset |
//! | `02 6E 02 p 00`: preset `p`'s name | `6E p`, the name, `00` |
//! | `02 70 02 p b`: band `b` (1 to 5) of preset `p` | `70 p b`, bandwidth, saved bandwidth, centre frequency, saved centre frequency (u16 LE each) |
//! | `02 72`: game/voice balance | 0 (all voice) to 255 (all game) |
//! | `02 76 01 v`: alert volume to `v` % | `76` |
//! | `02 7A 01 n`: alert volume, active (`n` 0) or saved (1) | the volume |
//! | `02 7C`: battery | bit 7 charging, bits 0 to 6 percent |
//! | `02 83 01 01`: the headset's information (only while docked) | as for `03` |
//! | `02 DA 01 0A`: headset firmware major | u32 LE at 0 |
//! | `02 D6 01 0A`: headset firmware minor | the minor at 0 |
//!
//! A preset's bandwidth is a multiple of its centre frequency times 4096; bands 1
//! and 5 have none (0). Gains go from -7 to 7 dB.
//!
//! # Never sent
//!
//! There is no [`Request`] for, and [`allowed`] refuses, everything else eh-fifty
//! knows: the save (`61`), which writes the active values over the ones the base
//! station keeps; the presets' gains, names and bands (`63`, `6D`, `6F`); the
//! microphone EQ (`71`, whose three presets eh-fifty can't name); the default
//! balance (`73`); the auto shut-off and brightness (`74`, `75`), which eh-fifty
//! found to do nothing; the stream port's mix (sliders 0 to 3 of `62`); every
//! request type eh-fifty doesn't list; and any payload outside the ranges above.

use candela_core::device::Battery;

/// The first byte of every request and reply.
pub const REPORT: u8 = 0x02;

/// The error of a request that needs the headset while it is off or out of range.
pub const HEADSET_AWAY: &str = "HID_ERROR_SLAVE_NO_SLAVE";

// Request types (eh-fifty's `_CommandType`), only those Candela sends.
const BASE_INFO: u8 = 0x03;
const HEADSET_STATUS: u8 = 0x54;
const BASE_FIRMWARE_MINOR: u8 = 0x55;
const SET_SLIDER: u8 = 0x62;
const SET_NOISE_GATE: u8 = 0x64;
const SET_EQ_PRESET: u8 = 0x67;
const GET_SLIDER: u8 = 0x68;
const GET_PRESET_GAINS: u8 = 0x69;
const GET_NOISE_GATE: u8 = 0x6A;
const GET_EQ_PRESET: u8 = 0x6C;
const GET_PRESET_NAME: u8 = 0x6E;
const GET_PRESET_BAND: u8 = 0x70;
const GET_BALANCE: u8 = 0x72;
const SET_ALERT_VOLUME: u8 = 0x76;
const GET_ALERT_VOLUME: u8 = 0x7A;
const GET_BATTERY: u8 = 0x7C;
const HEADSET_INFO: u8 = 0x83;
const HEADSET_FIRMWARE_MINOR: u8 = 0xD6;
const HEADSET_FIRMWARE_MAJOR: u8 = 0xDA;

/// The argument the headset's information request takes.
const HEADSET_INFO_ARG: u8 = 0x01;
/// The argument the headset's firmware requests take.
const HEADSET_FIRMWARE_ARG: u8 = 0x0A;

/// The equaliser presets, 1 to 3.
pub const PRESETS: std::ops::RangeInclusive<u8> = 1..=3;
/// The bands of a preset, 1 to 5.
pub const BANDS: std::ops::RangeInclusive<u8> = 1..=5;
/// The noise gate modes, by their number (eh-fifty's `NoiseGateMode`).
pub const NOISE_GATES: [&str; 4] = ["Streaming", "Night", "Home", "Tournament"];
/// A gain is sent and read as dB plus this.
const DB_OFFSET: i16 = 12;

/// A slider Candela sets (eh-fifty's `SliderType`; the stream port's four mix
/// sliders, 0 to 3, aren't among them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slider {
    Microphone,
    Sidetone,
}

impl Slider {
    pub fn number(self) -> u8 {
        match self {
            Slider::Microphone => 0x04,
            Slider::Sidetone => 0x05,
        }
    }

    fn of(number: u8) -> Option<Slider> {
        match number {
            0x04 => Some(Slider::Microphone),
            0x05 => Some(Slider::Sidetone),
            _ => None,
        }
    }
}

/// Every message Candela sends the base station. What isn't here can't be sent:
/// [`allowed`] lets out only the bytes of one of these, with its values in range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    BaseInfo,
    BaseFirmwareMinor,
    HeadsetStatus,
    /// A slider to a percentage, 0 to 100.
    SetSlider(Slider, u8),
    /// The noise gate to a mode, 0 to 3 ([`NOISE_GATES`]).
    SetNoiseGate(u8),
    /// The active equaliser preset, 1 to 3.
    SetEqPreset(u8),
    Slider(Slider),
    PresetGains(u8),
    NoiseGate,
    EqPreset,
    /// A preset's name (the active one, not the saved).
    PresetName(u8),
    /// One band of a preset: preset, band.
    PresetBand(u8, u8),
    Balance,
    /// The alert volume to a percentage, 0 to 100.
    SetAlertVolume(u8),
    /// The alert volume: the active value, or the one the base station keeps.
    AlertVolume {
        saved: bool,
    },
    Battery,
    HeadsetInfo,
    HeadsetFirmwareMajor,
    HeadsetFirmwareMinor,
}

impl Request {
    fn kind(self) -> u8 {
        match self {
            Request::BaseInfo => BASE_INFO,
            Request::BaseFirmwareMinor => BASE_FIRMWARE_MINOR,
            Request::HeadsetStatus => HEADSET_STATUS,
            Request::SetSlider(..) => SET_SLIDER,
            Request::SetNoiseGate(_) => SET_NOISE_GATE,
            Request::SetEqPreset(_) => SET_EQ_PRESET,
            Request::Slider(_) => GET_SLIDER,
            Request::PresetGains(_) => GET_PRESET_GAINS,
            Request::NoiseGate => GET_NOISE_GATE,
            Request::EqPreset => GET_EQ_PRESET,
            Request::PresetName(_) => GET_PRESET_NAME,
            Request::PresetBand(..) => GET_PRESET_BAND,
            Request::Balance => GET_BALANCE,
            Request::SetAlertVolume(_) => SET_ALERT_VOLUME,
            Request::AlertVolume { .. } => GET_ALERT_VOLUME,
            Request::Battery => GET_BATTERY,
            Request::HeadsetInfo => HEADSET_INFO,
            Request::HeadsetFirmwareMajor => HEADSET_FIRMWARE_MAJOR,
            Request::HeadsetFirmwareMinor => HEADSET_FIRMWARE_MINOR,
        }
    }

    fn payload(self) -> Vec<u8> {
        match self {
            Request::BaseInfo
            | Request::BaseFirmwareMinor
            | Request::HeadsetStatus
            | Request::NoiseGate
            | Request::EqPreset
            | Request::Balance
            | Request::Battery => Vec::new(),
            Request::SetSlider(s, v) => vec![s.number(), v],
            Request::SetNoiseGate(m) => vec![m],
            Request::SetEqPreset(p) => vec![p],
            Request::Slider(s) => vec![s.number()],
            Request::PresetGains(p) => vec![p],
            // eh-fifty's `get_eq_preset_name(preset, saved=False)`.
            Request::PresetName(p) => vec![p, 0],
            Request::PresetBand(p, b) => vec![p, b],
            Request::SetAlertVolume(v) => vec![v],
            Request::AlertVolume { saved } => vec![u8::from(saved)],
            Request::HeadsetInfo => vec![HEADSET_INFO_ARG],
            Request::HeadsetFirmwareMajor | Request::HeadsetFirmwareMinor => {
                vec![HEADSET_FIRMWARE_ARG]
            }
        }
    }

    /// The request as it goes out: `02`, its type, then the payload's length and
    /// the payload when there is one (eh-fifty's `_request`).
    pub fn bytes(self) -> Vec<u8> {
        let payload = self.payload();
        let mut out = vec![REPORT, self.kind()];
        if !payload.is_empty() {
            out.push(payload.len() as u8);
            out.extend(payload);
        }
        out
    }

    /// Whether its values are in range (eh-fifty's assertions).
    fn in_range(self) -> bool {
        match self {
            Request::SetSlider(_, v) | Request::SetAlertVolume(v) => v <= 100,
            Request::SetNoiseGate(m) => usize::from(m) < NOISE_GATES.len(),
            Request::SetEqPreset(p) | Request::PresetGains(p) | Request::PresetName(p) => {
                PRESETS.contains(&p)
            }
            Request::PresetBand(p, b) => PRESETS.contains(&p) && BANDS.contains(&b),
            _ => true,
        }
    }

    /// The request whose bytes these are, if they are one Candela sends, with its
    /// values in range.
    pub fn parse(bytes: &[u8]) -> Option<Request> {
        let [REPORT, kind, rest @ ..] = bytes else {
            return None;
        };
        let payload = match rest {
            [] => &[][..],
            [len, payload @ ..] if *len > 0 && usize::from(*len) == payload.len() => payload,
            _ => return None,
        };
        let request = match (*kind, payload) {
            (BASE_INFO, []) => Request::BaseInfo,
            (BASE_FIRMWARE_MINOR, []) => Request::BaseFirmwareMinor,
            (HEADSET_STATUS, []) => Request::HeadsetStatus,
            (SET_SLIDER, [s, v]) => Request::SetSlider(Slider::of(*s)?, *v),
            (SET_NOISE_GATE, [m]) => Request::SetNoiseGate(*m),
            (SET_EQ_PRESET, [p]) => Request::SetEqPreset(*p),
            (GET_SLIDER, [s]) => Request::Slider(Slider::of(*s)?),
            (GET_PRESET_GAINS, [p]) => Request::PresetGains(*p),
            (GET_NOISE_GATE, []) => Request::NoiseGate,
            (GET_EQ_PRESET, []) => Request::EqPreset,
            (GET_PRESET_NAME, [p, 0]) => Request::PresetName(*p),
            (GET_PRESET_BAND, [p, b]) => Request::PresetBand(*p, *b),
            (GET_BALANCE, []) => Request::Balance,
            (SET_ALERT_VOLUME, [v]) => Request::SetAlertVolume(*v),
            (GET_ALERT_VOLUME, [n @ (0 | 1)]) => Request::AlertVolume { saved: *n == 1 },
            (GET_BATTERY, []) => Request::Battery,
            (HEADSET_INFO, [HEADSET_INFO_ARG]) => Request::HeadsetInfo,
            (HEADSET_FIRMWARE_MAJOR, [HEADSET_FIRMWARE_ARG]) => Request::HeadsetFirmwareMajor,
            (HEADSET_FIRMWARE_MINOR, [HEADSET_FIRMWARE_ARG]) => Request::HeadsetFirmwareMinor,
            _ => return None,
        };
        request.in_range().then_some(request)
    }

    /// Whether it changes one of the base station's settings (the rest only read).
    #[cfg(test)]
    pub fn changes(self) -> bool {
        matches!(
            self,
            Request::SetSlider(..)
                | Request::SetNoiseGate(_)
                | Request::SetEqPreset(_)
                | Request::SetAlertVolume(_)
        )
    }

    /// Whether `data`, a reply that is done, can be this request's: the replies
    /// that repeat their request (eh-fifty's assertions on them) must repeat this
    /// one. Others (the battery, a status byte) can't be told apart.
    pub fn answered_by(self, data: &[u8]) -> bool {
        let echo = |head: &[u8]| data.starts_with(head);
        match self {
            Request::SetSlider(s, _) => echo(&[SET_SLIDER, s.number()]),
            Request::SetNoiseGate(m) => echo(&[m]),
            Request::SetEqPreset(p) => echo(&[SET_EQ_PRESET, p]),
            Request::SetAlertVolume(_) => echo(&[SET_ALERT_VOLUME]),
            Request::Slider(s) => echo(&[GET_SLIDER, s.number()]),
            Request::PresetGains(p) => echo(&[GET_PRESET_GAINS, p]),
            Request::NoiseGate => echo(&[GET_NOISE_GATE]),
            Request::PresetName(p) => echo(&[GET_PRESET_NAME, p]),
            Request::PresetBand(p, b) => echo(&[GET_PRESET_BAND, p, b]),
            _ => true,
        }
    }
}

/// Whether `bytes` may go out: exactly the bytes of a [`Request`], its values in
/// range. Checked right before the only write.
pub fn allowed(bytes: &[u8]) -> bool {
    Request::parse(bytes).is_some_and(|r| r.bytes() == bytes)
}

/// What the base station answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Done, with the reply's data.
    Done(Vec<u8>),
    /// Refused, with the base station's message.
    Refused(String),
    /// Nothing to say (status `00`).
    Nothing,
}

/// A report read from the base station as a reply; `None` for any other report
/// (another report id, too short, an unknown status).
pub fn answer(report: &[u8]) -> Option<Answer> {
    let [REPORT, status, len, rest @ ..] = report else {
        return None;
    };
    // Some firmware gives a length longer than the report: cut to what came.
    let data = &rest[..usize::from(*len).min(rest.len())];
    match *status {
        0x00 => Some(Answer::Nothing),
        0x01 => Some(Answer::Refused(message(data))),
        0x02 => Some(Answer::Done(data.to_vec())),
        _ => None,
    }
}

/// An error reply's message: after four bytes, up to the first `00`.
fn message(data: &[u8]) -> String {
    let text = data.get(4..).unwrap_or_default();
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    String::from_utf8_lossy(&text[..end]).into_owned()
}

/// The headset as the base station sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeadsetStatus {
    pub on: bool,
    pub docked: bool,
}

pub fn headset_status(data: &[u8]) -> Option<HeadsetStatus> {
    let b = *data.first()?;
    Some(HeadsetStatus {
        docked: b & 0x01 != 0,
        on: b & 0x02 != 0,
    })
}

pub fn battery(data: &[u8]) -> Option<Battery> {
    let b = *data.first()?;
    Some(Battery {
        percent: (b & 0x7F).min(100),
        charging: b & 0x80 != 0,
    })
}

/// The game/voice balance: 0 all voice, 255 all game.
pub fn balance(data: &[u8]) -> Option<u8> {
    data.first().copied()
}

/// A slider's active and saved percentages.
pub fn slider(data: &[u8], slider: Slider) -> Option<(u8, u8)> {
    match data {
        [GET_SLIDER, s, active, saved, ..] if *s == slider.number() => {
            (*active <= 100 && *saved <= 100).then_some((*active, *saved))
        }
        _ => None,
    }
}

/// The noise gate's active and saved modes.
pub fn noise_gate(data: &[u8]) -> Option<(u8, u8)> {
    let ok = |m: u8| usize::from(m) < NOISE_GATES.len();
    match data {
        [GET_NOISE_GATE, active, saved, ..] if ok(*active) && ok(*saved) => Some((*active, *saved)),
        _ => None,
    }
}

/// The active equaliser preset.
pub fn eq_preset(data: &[u8]) -> Option<u8> {
    data.first().copied().filter(|p| PRESETS.contains(p))
}

/// A percentage (the alert volume).
pub fn percent(data: &[u8]) -> Option<u8> {
    data.first().copied().filter(|&v| v <= 100)
}

/// A preset's name.
pub fn preset_name(data: &[u8], preset: u8) -> Option<String> {
    match data {
        [GET_PRESET_NAME, p, name @ ..] if *p == preset && !name.is_empty() => {
            let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
            Some(String::from_utf8_lossy(&name[..end]).trim().to_string())
        }
        _ => None,
    }
}

/// A preset's five active gains, in dB.
pub fn preset_gains(data: &[u8], preset: u8) -> Option<[i8; 5]> {
    match data {
        [GET_PRESET_GAINS, p, gains @ ..] if *p == preset && gains.len() >= 10 => {
            Some(std::array::from_fn(|i| {
                (i16::from(gains[i]) - DB_OFFSET) as i8
            }))
        }
        _ => None,
    }
}

/// One band of a preset, as it is now (not the saved one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    pub centre_hz: u16,
    /// The bandwidth as a multiple of the centre frequency, times 4096; 0 for
    /// bands 1 and 5.
    pub width: u16,
}

pub fn preset_band(data: &[u8], preset: u8, band: u8) -> Option<Band> {
    match data {
        [GET_PRESET_BAND, p, b, values @ ..] if *p == preset && *b == band && values.len() >= 8 => {
            let word = |i: usize| u16::from_le_bytes([values[2 * i], values[2 * i + 1]]);
            Some(Band {
                width: word(0),
                centre_hz: word(2),
            })
        }
        _ => None,
    }
}

/// A firmware image header: the USB ids and when the firmware was built (in a time
/// zone nobody knows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageHeader {
    pub vid: u16,
    pub pid: u16,
    /// Year, month, day, hour, minute, second; `None` when they aren't a time.
    pub built: Option<(u16, u8, u8, u8, u8, u8)>,
}

pub fn image_header(data: &[u8]) -> Option<ImageHeader> {
    if data.len() < 15 {
        return None;
    }
    let word = |at: usize| u16::from_le_bytes([data[at], data[at + 1]]);
    let [month, day, hour, minute, second] = [data[10], data[11], data[12], data[13], data[14]];
    let time = (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour < 24
        && minute < 60
        && second < 61;
    Some(ImageHeader {
        vid: word(4),
        pid: word(6),
        built: time.then_some((word(8), month, day, hour, minute, second)),
    })
}

/// The base station's firmware major, from its information.
pub fn base_firmware_major(info: &[u8]) -> Option<u32> {
    let b = info.get(21..25)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The headset's firmware major.
pub fn headset_firmware_major(data: &[u8]) -> Option<u32> {
    let b = data.get(..4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// A firmware minor.
pub fn minor(data: &[u8]) -> Option<u8> {
    data.first().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every request Candela sends, with the bytes eh-fifty sends for it.
    fn known() -> Vec<(Request, Vec<u8>)> {
        use Request::*;
        vec![
            (BaseInfo, vec![0x02, 0x03]),
            (BaseFirmwareMinor, vec![0x02, 0x55]),
            (HeadsetStatus, vec![0x02, 0x54]),
            (
                SetSlider(super::Slider::Microphone, 80),
                vec![0x02, 0x62, 0x02, 0x04, 80],
            ),
            (
                SetSlider(super::Slider::Sidetone, 0),
                vec![0x02, 0x62, 0x02, 0x05, 0],
            ),
            (SetNoiseGate(3), vec![0x02, 0x64, 0x01, 0x03]),
            (SetEqPreset(2), vec![0x02, 0x67, 0x01, 0x02]),
            (
                Slider(super::Slider::Sidetone),
                vec![0x02, 0x68, 0x01, 0x05],
            ),
            (PresetGains(1), vec![0x02, 0x69, 0x01, 0x01]),
            (NoiseGate, vec![0x02, 0x6A]),
            (EqPreset, vec![0x02, 0x6C]),
            (PresetName(3), vec![0x02, 0x6E, 0x02, 0x03, 0x00]),
            (PresetBand(2, 5), vec![0x02, 0x70, 0x02, 0x02, 0x05]),
            (Balance, vec![0x02, 0x72]),
            (SetAlertVolume(100), vec![0x02, 0x76, 0x01, 100]),
            (AlertVolume { saved: false }, vec![0x02, 0x7A, 0x01, 0x00]),
            (AlertVolume { saved: true }, vec![0x02, 0x7A, 0x01, 0x01]),
            (Battery, vec![0x02, 0x7C]),
            (HeadsetInfo, vec![0x02, 0x83, 0x01, 0x01]),
            (HeadsetFirmwareMajor, vec![0x02, 0xDA, 0x01, 0x0A]),
            (HeadsetFirmwareMinor, vec![0x02, 0xD6, 0x01, 0x0A]),
        ]
    }

    #[test]
    fn requests_are_the_bytes_eh_fifty_sends() {
        for (request, bytes) in known() {
            assert_eq!(request.bytes(), bytes, "{request:?}");
            assert_eq!(Request::parse(&bytes), Some(request), "{bytes:02x?}");
            assert!(allowed(&bytes), "{bytes:02x?}");
        }
    }

    /// Payloads to try every request type with: every single byte, and pairs and
    /// triples of the values that matter (slider and preset numbers, the edges of
    /// the ranges), every second byte after a slider or preset number.
    fn payloads() -> Vec<Vec<u8>> {
        let values: [u8; 10] = [0, 1, 2, 3, 4, 5, 0x0A, 100, 101, 0xFF];
        let mut out: Vec<Vec<u8>> = vec![Vec::new()];
        out.extend((0..=255u8).map(|a| vec![a]));
        for &a in &values {
            for &b in &values {
                out.push(vec![a, b]);
                out.extend(values.iter().map(|&c| vec![a, b, c]));
            }
        }
        for a in 1..=5u8 {
            out.extend((0..=255u8).map(|b| vec![a, b]));
        }
        out
    }

    /// `kind` with `payload` as a request: with its length byte, and without.
    fn shapes(kind: u8, payload: &[u8]) -> [Vec<u8>; 2] {
        let mut framed = vec![REPORT, kind];
        if !payload.is_empty() {
            framed.push(payload.len() as u8);
        }
        framed.extend(payload);
        let mut raw = vec![REPORT, kind];
        raw.extend(payload);
        [framed, raw]
    }

    #[test]
    fn only_the_known_requests_are_allowed() {
        // Every request type with every payload above: what passes is a known
        // request (its bytes round-trip), of a known type, in range.
        use std::collections::BTreeSet;
        let payloads = payloads();
        let mut kinds = BTreeSet::new();
        let mut passed: BTreeSet<Vec<u8>> = BTreeSet::new();
        for kind in 0..=255u8 {
            for p in &payloads {
                for bytes in shapes(kind, p) {
                    if !allowed(&bytes) {
                        continue;
                    }
                    kinds.insert(kind);
                    let r = Request::parse(&bytes).unwrap();
                    assert_eq!(r.bytes(), bytes);
                    assert!(r.in_range(), "{bytes:02x?}");
                    passed.insert(bytes);
                }
            }
        }
        let want: BTreeSet<u8> = known().iter().map(|(r, _)| r.kind()).collect();
        assert_eq!(kinds, want);
        assert_eq!(
            want.into_iter().collect::<Vec<_>>(),
            [
                0x03, 0x54, 0x55, 0x62, 0x64, 0x67, 0x68, 0x69, 0x6A, 0x6C, 0x6E, 0x70, 0x72, 0x76,
                0x7A, 0x7C, 0x83, 0xD6, 0xDA
            ]
        );
        // 7 requests without a payload, 2 sliders × 101 values, 4 noise gates, the
        // 3 presets of 67, 69 and 6E, 15 bands, 101 alert volumes, 2 sliders read,
        // 2 alert volume reads and the 3 headset requests: nothing else.
        assert_eq!(passed.len(), 7 + 202 + 4 + 9 + 15 + 101 + 2 + 2 + 3);
        // What eh-fifty can send and Candela never does, whatever the payload.
        for kind in [
            0x61, 0x63, 0x6D, 0x6F, 0x71, 0x73, 0x74, 0x75, 0x77, 0x78, 0x79, 0x7B,
        ] {
            for p in &payloads {
                for bytes in shapes(kind, p) {
                    assert!(!allowed(&bytes), "{bytes:02x?}");
                }
            }
        }
        // The stream port's mix sliders, values out of range, other report ids.
        for s in 0..=3u8 {
            assert!(!allowed(&[0x02, 0x62, 0x02, s, 50]));
            assert!(!allowed(&[0x02, 0x68, 0x01, s]));
        }
        assert!(!allowed(&[0x02, 0x62, 0x02, 0x04, 101]));
        assert!(!allowed(&[0x02, 0x64, 0x01, 0x04]));
        assert!(!allowed(&[0x02, 0x67, 0x01, 0x00]));
        assert!(!allowed(&[0x02, 0x67, 0x01, 0x04]));
        assert!(!allowed(&[0x02, 0x70, 0x02, 0x01, 0x06]));
        assert!(!allowed(&[0x02, 0x76, 0x01, 0xFF]));
        assert!(!allowed(&[0x02, 0x7A, 0x01, 0x02]));
        assert!(
            !allowed(&[0x02, 0x6E, 0x02, 0x01, 0x01]),
            "saved names aren't read"
        );
        assert!(!allowed(&[0x02, 0x83, 0x01, 0x00]));
        assert!(
            !allowed(&[0x00, 0x02, 0x7C]),
            "the framing is added after the check"
        );
        assert!(!allowed(&[0x01, 0x7C]) && !allowed(&[]) && !allowed(&[0x02]));
        assert!(!allowed(&[0x02, 0x7C, 0x00]), "no zero-length payload");
        assert!(
            !allowed(&[0x02, 0x62, 0x03, 0x04, 0x50]),
            "a length that lies"
        );
        // A request built out of range in code is refused too.
        for r in [
            Request::SetSlider(Slider::Microphone, 101),
            Request::SetNoiseGate(4),
            Request::SetEqPreset(0),
            Request::SetAlertVolume(200),
            Request::PresetBand(4, 1),
        ] {
            assert!(!allowed(&r.bytes()), "{r:?}");
        }
    }

    #[test]
    fn only_the_four_settings_change_anything() {
        let changing: Vec<Request> = known()
            .into_iter()
            .map(|(r, _)| r)
            .filter(|r| r.changes())
            .collect();
        assert_eq!(
            changing,
            [
                Request::SetSlider(Slider::Microphone, 80),
                Request::SetSlider(Slider::Sidetone, 0),
                Request::SetNoiseGate(3),
                Request::SetEqPreset(2),
                Request::SetAlertVolume(100),
            ]
        );
    }

    #[test]
    fn replies_are_read_as_eh_fifty_reads_them() {
        assert_eq!(
            answer(&[0x02, 0x02, 0x01, 0x85, 0xEE]),
            Some(Answer::Done(vec![0x85]))
        );
        // A length longer than the report is cut to it.
        assert_eq!(
            answer(&[0x02, 0x02, 0x30, 0x01, 0x02]),
            Some(Answer::Done(vec![0x01, 0x02]))
        );
        assert_eq!(answer(&[0x02, 0x00, 0x00]), Some(Answer::Nothing));
        let mut error = vec![0x02, 0x01, 0x00, 0x05, 0x00, 0x00, 0x01];
        error.extend(HEADSET_AWAY.as_bytes());
        error.push(0x00);
        error[2] = (error.len() - 3) as u8;
        error.extend([0xAA; 8]);
        assert_eq!(answer(&error), Some(Answer::Refused(HEADSET_AWAY.into())));
        assert_eq!(answer(&[0x01, 0x02, 0x01, 0x00]), None, "another report");
        assert_eq!(answer(&[0x02, 0x03, 0x00]), None, "an unknown status");
        assert_eq!(answer(&[0x02, 0x02]), None);

        assert_eq!(
            headset_status(&[0x03]),
            Some(HeadsetStatus {
                on: true,
                docked: true
            })
        );
        assert_eq!(
            headset_status(&[0x02]),
            Some(HeadsetStatus {
                on: true,
                docked: false
            })
        );
        assert_eq!(
            headset_status(&[0x01]),
            Some(HeadsetStatus {
                on: false,
                docked: true
            })
        );
        assert_eq!(
            battery(&[0x80 | 76]),
            Some(Battery {
                percent: 76,
                charging: true
            })
        );
        assert_eq!(
            battery(&[100]),
            Some(Battery {
                percent: 100,
                charging: false
            })
        );
        assert_eq!(battery(&[0x7F]).unwrap().percent, 100);
        assert_eq!(
            slider(&[0x68, 0x04, 70, 50], Slider::Microphone),
            Some((70, 50))
        );
        assert_eq!(slider(&[0x68, 0x05, 70, 50], Slider::Microphone), None);
        assert_eq!(slider(&[0x68, 0x04, 170, 50], Slider::Microphone), None);
        assert_eq!(noise_gate(&[0x6A, 0x02, 0x01]), Some((2, 1)));
        assert_eq!(noise_gate(&[0x6A, 0x04, 0x01]), None);
        assert_eq!(eq_preset(&[0x02]), Some(2));
        assert_eq!(eq_preset(&[0x00]), None);
        assert_eq!(percent(&[55]), Some(55));
        assert_eq!(
            preset_name(&[0x6E, 0x01, b'P', b'R', b'O', 0x00, b'x'], 1),
            Some("PRO".into())
        );
        assert_eq!(preset_name(&[0x6E, 0x02, b'P'], 1), None);
        let gains = [0x69, 0x03, 12, 5, 19, 13, 11, 0, 0, 0, 0, 0];
        assert_eq!(preset_gains(&gains, 3), Some([0, -7, 7, 1, -1]));
        assert_eq!(preset_gains(&gains[..11], 3), None);
        // Bandwidth 1.0 (4096) at 1 kHz, saved values after each.
        let band = [
            0x70, 0x02, 0x03, 0x00, 0x10, 0x00, 0x08, 0xE8, 0x03, 0x20, 0x03,
        ];
        assert_eq!(
            preset_band(&band, 2, 3),
            Some(Band {
                centre_hz: 1000,
                width: 4096
            })
        );
        assert_eq!(preset_band(&band, 2, 4), None);
    }

    #[test]
    fn image_headers_are_read_like_eh_fifty_reads_them() {
        // eh-fifty's own test vector, a headset's header.
        let header: Vec<u8> = (0..76)
            .step_by(2)
            .map(|i| {
                u8::from_str_radix(
                    &"f001010800002f00e5070c060a370c0000f80101081c9c000000fc0101080502010812020108"
                        [i..i + 2],
                    16,
                )
                .unwrap()
            })
            .collect();
        let h = image_header(&header).unwrap();
        assert_eq!((h.vid, h.pid), (0x0000, 0x002F));
        assert_eq!(h.built, Some((2021, 12, 6, 10, 55, 12)));
        assert_eq!(image_header(&header[..14]), None);
        let mut odd = header.clone();
        odd[10] = 13;
        assert_eq!(image_header(&odd).unwrap().built, None, "no month 13");
        // The base station's firmware major sits at 21: here `1C 9C 00 00`.
        assert_eq!(base_firmware_major(&header), Some(0x9C1C));
        assert_eq!(base_firmware_major(&header[..24]), None);
        assert_eq!(headset_firmware_major(&[0x2A, 0x01, 0, 0, 9]), Some(0x012A));
        assert_eq!(minor(&[7]), Some(7));
    }

    #[test]
    fn replies_that_repeat_their_request_must_repeat_this_one() {
        assert!(Request::SetSlider(Slider::Sidetone, 9).answered_by(&[0x62, 0x05]));
        assert!(!Request::SetSlider(Slider::Sidetone, 9).answered_by(&[0x62, 0x04]));
        assert!(Request::SetNoiseGate(2).answered_by(&[0x02]));
        assert!(!Request::SetNoiseGate(2).answered_by(&[0x03]));
        assert!(Request::SetEqPreset(3).answered_by(&[0x67, 0x03]));
        assert!(!Request::SetEqPreset(3).answered_by(&[0x67, 0x01]));
        assert!(Request::SetAlertVolume(40).answered_by(&[0x76]));
        assert!(!Request::SetAlertVolume(40).answered_by(&[0x62, 0x04]));
        assert!(Request::PresetBand(1, 2).answered_by(&[0x70, 0x01, 0x02, 0, 0]));
        assert!(!Request::PresetBand(1, 2).answered_by(&[0x70, 0x01, 0x03, 0, 0]));
        assert!(!Request::NoiseGate.answered_by(&[0x68, 0x04, 1, 1]));
        assert!(Request::Battery.answered_by(&[0x50]));
    }
}

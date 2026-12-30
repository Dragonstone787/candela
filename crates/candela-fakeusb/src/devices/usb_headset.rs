//! A made-up USB headset (`1209:0002`): USB Audio Class 1.0 at full speed, with
//! headphones and a microphone and the units a headset usually has, for trying
//! Candela's standard headset controls (`candela_audio::controls`) on a real
//! Windows or Linux sound driver.
//!
//! Its audio function, by unit and terminal id:
//!
//! ```text
//! 1 stream from the PC (USB streaming, 2 ch) ─┐
//!                                             5 mixer ── 6 headphones' volume, mute ── 3 headphones (Headset)
//! 4 microphone (Headset, 1 ch) ┬─ 7 sidetone's volume, mute ─┘
//!                              └─ 8 mic's volume, mute, automatic gain ── 9 recording to the PC (USB streaming)
//! ```
//!
//! The mixer adds the stream and the sidetone and has no control of its own. The
//! feature units answer GET_CUR, GET_MIN, GET_MAX and GET_RES for their volumes
//! and GET_CUR for their mutes and automatic gain, SET_CUR for all of them, and
//! nothing else; each value is kept, and every SET_CUR is recorded with its time
//! (`sets` in the state), so a test can tell what the PC wrote and when. The
//! streaming interfaces have an alternate setting 1 with an isochronous endpoint
//! (playback OUT 01, recording IN 82); the server answers transfers on them at
//! once with every packet missed, so no sound flows.
//!
//! From the USB Audio Class 1.0 specification as Candela knows it (the layout of
//! each descriptor, the request codes, control selectors and terminal types). The
//! units, their ids, ranges and first values, the strings, the endpoints' sizes and
//! the sample format are this tool's own (`docs/develop/fake-usb-devices.md`).

use super::{FakeDevice, HidSpec};
use crate::usb::{Control, DESC_CONFIG, DESC_ENDPOINT, DESC_INTERFACE};
use serde_json::{Value, json};
use std::time::Instant;

/// The ids, strings and power. The HID parts of a [`HidSpec`] stay unused: the
/// headset has no HID interface, and its configuration is its own
/// ([`config_descriptor`]).
pub static SPEC: HidSpec = HidSpec {
    vid: 0x1209,
    pid: 0x0002,
    bcd_device: 0x0100,
    manufacturer: "Candela",
    product: "Test Headset",
    serial: Some("HS0001"),
    self_powered: false,
    max_power_ma: 100,
    in_ep: 0x8F,
    in_packet: 0,
    out_ep: None,
    interval: 1,
    report_descriptor: &[],
    bulk: None,
};

/// Class-specific descriptor types and the audio control interface's subtypes.
const CS_INTERFACE: u8 = 0x24;
const CS_ENDPOINT: u8 = 0x25;
const HEADER: u8 = 0x01;
const INPUT_TERMINAL: u8 = 0x02;
const OUTPUT_TERMINAL: u8 = 0x03;
const MIXER_UNIT: u8 = 0x04;
const FEATURE_UNIT: u8 = 0x06;
/// The streaming interfaces' subtypes.
const AS_GENERAL: u8 = 0x01;
const FORMAT_TYPE: u8 = 0x02;
const EP_GENERAL: u8 = 0x01;

/// Terminal types.
const USB_STREAMING: u16 = 0x0101;
const HEADSET: u16 = 0x0402;

/// Feature unit control selectors, and their bits in `bmaControls`.
const MUTE: u8 = 0x01;
const VOLUME: u8 = 0x02;
const AGC: u8 = 0x07;
const BIT_MUTE: u8 = 1 << 0;
const BIT_VOLUME: u8 = 1 << 1;
const BIT_AGC: u8 = 1 << 6;

/// Class requests.
const SET_CUR: u8 = 0x01;
const GET_CUR: u8 = 0x81;
const GET_MIN: u8 = 0x82;
const GET_MAX: u8 = 0x83;
const GET_RES: u8 = 0x84;
/// The endpoints' sampling frequency control.
const SAMPLING_FREQ: u8 = 0x01;

/// The interfaces.
const AUDIO_CONTROL: u8 = 0;
const PLAYBACK: u8 = 1;
const RECORDING: u8 = 2;
/// The isochronous endpoints.
const PLAYBACK_EP: u8 = 0x01;
const RECORDING_EP: u8 = 0x82;
const RATE: u32 = 48_000;

/// The ids of the terminals and units.
const IT_STREAM: u8 = 1;
const OT_HEADPHONES: u8 = 3;
const IT_MIC: u8 = 4;
const MU_MIX: u8 = 5;
const FU_HEADPHONES: u8 = 6;
const FU_SIDETONE: u8 = 7;
const FU_MIC: u8 = 8;
const OT_RECORDING: u8 = 9;

/// One feature unit's controls on its master channel. Volumes in 1/256 dB, as the
/// class has them.
#[derive(Clone, Debug)]
struct Unit {
    id: u8,
    name: &'static str,
    mute: bool,
    volume: i16,
    min: i16,
    max: i16,
    res: i16,
    /// It has automatic gain control, and whether it is on.
    agc: Option<bool>,
}

impl Unit {
    fn bits(&self) -> u8 {
        BIT_MUTE | BIT_VOLUME | if self.agc.is_some() { BIT_AGC } else { 0 }
    }

    /// A volume set to `raw`: kept in the range and on its steps, as the PC's driver
    /// would see it read back.
    fn put_volume(&mut self, raw: i16) {
        let steps = ((i32::from(raw.clamp(self.min, self.max)) - i32::from(self.min)) as f64 / f64::from(self.res)).round();
        self.volume = (i32::from(self.min) + steps as i32 * i32::from(self.res)).clamp(i32::from(self.min), i32::from(self.max)) as i16;
    }
}

/// Decibels as the class writes them (1/256 dB).
const fn db(whole: i16) -> i16 {
    whole * 256
}

/// The descriptors of the audio function after the configuration's own, in order.
fn function_descriptors() -> Vec<u8> {
    let mut ac = Vec::new();
    // Input terminal: [len, CS, INPUT_TERMINAL, id, type, assoc, channels, config, names, string]
    let input = |id: u8, kind: u16, assoc: u8, channels: u8, config: u16| {
        let [k0, k1] = kind.to_le_bytes();
        let [c0, c1] = config.to_le_bytes();
        vec![12, CS_INTERFACE, INPUT_TERMINAL, id, k0, k1, assoc, channels, c0, c1, 0, 0]
    };
    let output = |id: u8, kind: u16, assoc: u8, source: u8| {
        let [k0, k1] = kind.to_le_bytes();
        vec![9, CS_INTERFACE, OUTPUT_TERMINAL, id, k0, k1, assoc, source, 0]
    };
    // Feature unit, one byte per channel's controls: the master's, then each
    // channel's (none here).
    let feature = |id: u8, source: u8, master: u8, channels: u8| {
        let mut d = vec![7 + channels + 1, CS_INTERFACE, FEATURE_UNIT, id, source, 1, master];
        d.extend(std::iter::repeat_n(0, usize::from(channels)));
        d.push(0);
        d
    };
    let units = UsbHeadset::new(0).units;
    let bits = |id: u8| units.iter().find(|u| u.id == id).map_or(0, Unit::bits);
    ac.extend(input(IT_STREAM, USB_STREAMING, 0, 2, 0x0003));
    ac.extend(output(OT_HEADPHONES, HEADSET, IT_MIC, FU_HEADPHONES));
    ac.extend(input(IT_MIC, HEADSET, OT_HEADPHONES, 1, 0x0000));
    // Mixer: two pins (the stream's 2 channels, the sidetone's 1), 2 channels out;
    // 3 x 2 = 6 bits of controls in one byte, none programmable.
    ac.extend([13, CS_INTERFACE, MIXER_UNIT, MU_MIX, 2, IT_STREAM, FU_SIDETONE, 2, 0x03, 0x00, 0, 0x00, 0]);
    ac.extend(feature(FU_HEADPHONES, MU_MIX, bits(FU_HEADPHONES), 2));
    ac.extend(feature(FU_SIDETONE, IT_MIC, bits(FU_SIDETONE), 1));
    ac.extend(feature(FU_MIC, IT_MIC, bits(FU_MIC), 1));
    ac.extend(output(OT_RECORDING, USB_STREAMING, 0, FU_MIC));
    let total = (10 + ac.len()) as u16;
    let [t0, t1] = total.to_le_bytes();
    let mut d = vec![9, DESC_INTERFACE, AUDIO_CONTROL, 0, 0, 1, 1, 0, 0];
    d.extend([10, CS_INTERFACE, HEADER, 0x00, 0x01, t0, t1, 2, PLAYBACK, RECORDING]);
    d.extend(ac);
    // A streaming interface: alternate setting 0 without endpoints, 1 with 16-bit
    // PCM at 48 kHz and its isochronous endpoint.
    let streaming = |number: u8, terminal: u8, channels: u8, ep: u8, attributes: u8| {
        let packet = (RATE / 1000) as u16 * u16::from(channels) * 2;
        let [p0, p1] = packet.to_le_bytes();
        let [r0, r1, r2, _] = RATE.to_le_bytes();
        let mut d = vec![9, DESC_INTERFACE, number, 0, 0, 1, 2, 0, 0];
        d.extend([9, DESC_INTERFACE, number, 1, 1, 1, 2, 0, 0]);
        d.extend([7, CS_INTERFACE, AS_GENERAL, terminal, 1, 0x01, 0x00]);
        d.extend([11, CS_INTERFACE, FORMAT_TYPE, 0x01, channels, 2, 16, 1, r0, r1, r2]);
        d.extend([9, DESC_ENDPOINT, ep, attributes, p0, p1, 1, 0, 0]);
        d.extend([7, CS_ENDPOINT, EP_GENERAL, 0x01, 0, 0, 0]);
        d
    };
    // Playback adaptive (0x09), recording asynchronous (0x05).
    d.extend(streaming(PLAYBACK, IT_STREAM, 2, PLAYBACK_EP, 0x09));
    d.extend(streaming(RECORDING, OT_RECORDING, 1, RECORDING_EP, 0x05));
    d
}

/// The whole configuration: three interfaces, bus-powered, 100 mA.
pub fn config_descriptor() -> Vec<u8> {
    let body = function_descriptors();
    let total = (9 + body.len()) as u16;
    let [t0, t1] = total.to_le_bytes();
    let mut d = vec![9, DESC_CONFIG, t0, t1, 3, 1, 0, 0x80, (SPEC.max_power_ma / 2) as u8];
    d.extend(body);
    d
}

/// One SET_CUR as the headset took it.
#[derive(Clone, Debug)]
struct Set {
    /// Seconds since the fake was made.
    t: f64,
    unit: &'static str,
    control: &'static str,
    /// What it holds after the request (dB for a volume).
    value: Value,
}

pub struct UsbHeadset {
    index: usize,
    born: Instant,
    units: Vec<Unit>,
    /// Alternate settings of the streaming interfaces.
    alt: [u8; 2],
    /// Sampling frequency of each isochronous endpoint, once set.
    rates: [u32; 2],
    sets: Vec<Set>,
    /// Isochronous transfers refused, by endpoint.
    iso: [u64; 2],
    /// Class requests it didn't know (stalled), for a test to see.
    unknown: Vec<String>,
}

impl UsbHeadset {
    pub fn new(index: usize) -> Self {
        let unit = |id, name, volume, (min, max, res), agc| Unit { id, name, mute: false, volume, min, max, res, agc };
        Self {
            index,
            born: Instant::now(),
            units: vec![
                unit(FU_HEADPHONES, "headphones", db(-10), (db(-40), 0, 128), None),
                unit(FU_SIDETONE, "sidetone", db(-12), (db(-30), 0, db(1)), None),
                unit(FU_MIC, "microphone", 0, (db(-12), db(12), 192), Some(true)),
            ],
            alt: [0; 2],
            rates: [RATE; 2],
            sets: Vec::new(),
            iso: [0; 2],
            unknown: Vec::new(),
        }
    }

    fn unit(&mut self, id: u8) -> Option<&mut Unit> {
        self.units.iter_mut().find(|u| u.id == id)
    }

    /// A class request to the audio control interface: `entity` the unit, `selector`
    /// the control, `channel` 0 (the master: the only one with controls here).
    fn audio_control(&mut self, request: u8, entity: u8, selector: u8, channel: u8, data: &[u8], now: Instant) -> Option<Control> {
        let t = now.saturating_duration_since(self.born).as_secs_f64();
        let unit = self.units.iter_mut().find(|u| u.id == entity)?;
        if channel != 0 {
            return None;
        }
        let one = |v: bool| Control::Data(vec![u8::from(v)]);
        let two = |v: i16| Control::Data(v.to_le_bytes().to_vec());
        let set = |control: &'static str, value: Value| Set { t, unit: unit_name(entity), control, value };
        match (selector, request) {
            (MUTE, GET_CUR) => Some(one(unit.mute)),
            (MUTE, SET_CUR) if data.len() == 1 => {
                unit.mute = data[0] != 0;
                let s = set("mute", json!(unit.mute));
                self.sets.push(s);
                Some(Control::Data(Vec::new()))
            }
            (VOLUME, GET_CUR) => Some(two(unit.volume)),
            (VOLUME, GET_MIN) => Some(two(unit.min)),
            (VOLUME, GET_MAX) => Some(two(unit.max)),
            (VOLUME, GET_RES) => Some(two(unit.res)),
            (VOLUME, SET_CUR) if data.len() == 2 => {
                unit.put_volume(i16::from_le_bytes([data[0], data[1]]));
                let s = set("volume", json!(f64::from(unit.volume) / 256.0));
                self.sets.push(s);
                Some(Control::Data(Vec::new()))
            }
            (AGC, GET_CUR) => unit.agc.map(one),
            (AGC, SET_CUR) if data.len() == 1 && unit.agc.is_some() => {
                unit.agc = Some(data[0] != 0);
                let s = set("agc", json!(data[0] != 0));
                self.sets.push(s);
                Some(Control::Data(Vec::new()))
            }
            _ => None,
        }
    }

    /// Which streaming interface, by number.
    fn streaming(number: u8) -> Option<usize> {
        match number {
            PLAYBACK => Some(0),
            RECORDING => Some(1),
            _ => None,
        }
    }
}

fn unit_name(id: u8) -> &'static str {
    match id {
        FU_HEADPHONES => "headphones",
        FU_SIDETONE => "sidetone",
        FU_MIC => "microphone",
        _ => "?",
    }
}

impl FakeDevice for UsbHeadset {
    fn spec(&self) -> &'static HidSpec {
        &SPEC
    }

    /// Two of them differ by their serial numbers: HS0001, HS0002, ...
    fn serial(&self) -> Option<String> {
        Some(format!("HS{:04}", self.index + 1))
    }

    fn config_descriptor(&self) -> Option<Vec<u8>> {
        Some(config_descriptor())
    }

    fn interfaces(&self) -> Option<Vec<(u8, u8, u8)>> {
        Some(vec![(1, 1, 0), (1, 2, 0), (1, 2, 0)])
    }

    fn control(&mut self, setup: [u8; 8], data: &[u8], now: Instant) -> Option<Control> {
        let [request_type, request, value_lo, value_hi, index_lo, index_hi, len_lo, len_hi] = setup;
        let length = usize::from(u16::from_le_bytes([len_lo, len_hi]));
        let cut = |c: Control| match c {
            Control::Data(mut d) => {
                d.truncate(length);
                Control::Data(d)
            }
            other => other,
        };
        match (request_type, request) {
            // No HID interface: its descriptors don't exist.
            (0x81, 0x06) => Some(Control::Stall),
            // SET_INTERFACE: the streaming interfaces have alternate settings 0 and 1.
            (0x01, 0x0B) => Some(match (Self::streaming(index_lo), value_lo) {
                (Some(i), alt @ (0 | 1)) => {
                    self.alt[i] = alt;
                    Control::Data(Vec::new())
                }
                (None, 0) if index_lo == AUDIO_CONTROL => Control::Data(Vec::new()),
                _ => Control::Stall,
            }),
            // GET_INTERFACE.
            (0x81, 0x0A) => Some(match Self::streaming(index_lo) {
                Some(i) => cut(Control::Data(vec![self.alt[i]])),
                None if index_lo == AUDIO_CONTROL => cut(Control::Data(vec![0])),
                None => Control::Stall,
            }),
            // Class requests to the audio control interface (wIndex: entity, interface).
            (0x21 | 0xA1, _) if index_lo == AUDIO_CONTROL => {
                let answer = self.audio_control(request, index_hi, value_hi, value_lo, data, now);
                if answer.is_none() {
                    self.unknown.push(format!("{request_type:02x} {request:02x} unit {index_hi} control {value_hi:02x} channel {value_lo}"));
                }
                Some(answer.map_or(Control::Stall, cut))
            }
            // The endpoints' sampling frequency (3 bytes), the one rate they have.
            (0x22 | 0xA2, SET_CUR | GET_CUR) if value_hi == SAMPLING_FREQ => {
                let i = match index_lo {
                    PLAYBACK_EP => 0,
                    RECORDING_EP => 1,
                    _ => return Some(Control::Stall),
                };
                if request == GET_CUR {
                    let [a, b, c, _] = self.rates[i].to_le_bytes();
                    return Some(cut(Control::Data(vec![a, b, c])));
                }
                match data {
                    [a, b, c] if u32::from_le_bytes([*a, *b, *c, 0]) == RATE => {
                        self.rates[i] = RATE;
                        Some(Control::Data(Vec::new()))
                    }
                    _ => Some(Control::Stall),
                }
            }
            // Any other class request: stalled, and noted.
            (0x21 | 0xA1 | 0x22 | 0xA2, _) => {
                self.unknown.push(format!("{request_type:02x} {request:02x} value {value_hi:02x}{value_lo:02x} index {index_hi:02x}{index_lo:02x}"));
                Some(Control::Stall)
            }
            _ => None,
        }
    }

    fn isochronous(&mut self, ep: u8) {
        match ep {
            PLAYBACK_EP => self.iso[0] += 1,
            RECORDING_EP => self.iso[1] += 1,
            _ => {}
        }
    }

    /// Nothing comes as a report: it has no HID interface.
    fn output_report(&mut self, _data: &[u8], _now: Instant) -> Vec<Vec<u8>> {
        Vec::new()
    }

    fn tell(&mut self, what: &str) -> Result<(), String> {
        match what {
            // The headset's own buttons (a mute switch on the boom) change a value
            // without the PC: Candela must read it again, not write it back.
            "mic-mute" | "mic-unmute" => {
                let on = what == "mic-mute";
                self.unit(FU_MIC).ok_or("no mic")?.mute = on;
                Ok(())
            }
            "forget" => {
                self.sets.clear();
                Ok(())
            }
            _ => Err(format!("{what}: it knows hang, work, mic-mute, mic-unmute and forget")),
        }
    }

    fn state(&self, _now: Instant) -> Value {
        let units: serde_json::Map<String, Value> = self
            .units
            .iter()
            .map(|u| {
                let mut v = json!({
                    "unit": u.id,
                    "mute": u.mute,
                    "volume_db": f64::from(u.volume) / 256.0,
                    "range_db": [f64::from(u.min) / 256.0, f64::from(u.max) / 256.0, f64::from(u.res) / 256.0],
                });
                if let Some(agc) = u.agc {
                    v["agc"] = json!(agc);
                }
                (u.name.to_string(), v)
            })
            .collect();
        let sets: Vec<Value> = self
            .sets
            .iter()
            .map(|s| json!({ "t": (s.t * 1000.0).round() / 1000.0, "unit": s.unit, "control": s.control, "value": s.value }))
            .collect();
        json!({
            "serial": self.serial(),
            "units": units,
            "alt_settings": { "playback": self.alt[0], "recording": self.alt[1] },
            "sampling_hz": { "playback": self.rates[0], "recording": self.rates[1] },
            "sets": sets,
            "iso_refused": { "playback": self.iso[0], "recording": self.iso[1] },
            "unknown": self.unknown,
        })
    }

    fn summary(&self, _now: Instant) -> String {
        let mut s = String::new();
        for u in &self.units {
            s += &format!(
                "  {}: {:.2} dB{}{}\n",
                u.name,
                f64::from(u.volume) / 256.0,
                if u.mute { ", muted" } else { "" },
                match u.agc {
                    Some(true) => ", automatic gain on",
                    Some(false) => ", automatic gain off",
                    None => "",
                }
            );
        }
        s += &format!("  {} SET_CUR so far; streaming alt {:?}\n", self.sets.len(), self.alt);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usb;

    /// What a strict host checks in the descriptors, parsed here on their own:
    /// every length adds up, the audio control header's total and collection are
    /// right, every unit's sources exist and its length fits its channels, the
    /// terminals pair up, and each streaming interface's endpoint is what its
    /// format needs.
    #[test]
    fn the_descriptors_hold_up_to_a_strict_parser() {
        let c = config_descriptor();
        assert_eq!(usize::from(u16::from_le_bytes([c[2], c[3]])), c.len(), "wTotalLength");
        // Walk them: every bLength at least 2 and inside the whole.
        let mut parts = Vec::new();
        let mut at = 0;
        while at < c.len() {
            let len = usize::from(c[at]);
            assert!(len >= 2 && at + len <= c.len(), "a descriptor at {at} of {len} bytes");
            parts.push(&c[at..at + len]);
            at += len;
        }
        assert_eq!(at, c.len());
        assert_eq!(parts[0][1], DESC_CONFIG);
        let interfaces: Vec<&[u8]> = parts.iter().copied().filter(|d| d[1] == DESC_INTERFACE).collect();
        let numbers: std::collections::BTreeSet<u8> = interfaces.iter().map(|d| d[2]).collect();
        assert_eq!(usize::from(parts[0][4]), numbers.len(), "bNumInterfaces");
        for d in &interfaces {
            assert_eq!(d.len(), 9);
        }
        // The audio control interface: its class-specific descriptors follow it up
        // to the next interface.
        let ac_at = parts.iter().position(|d| d[1] == DESC_INTERFACE && d[5] == 1 && d[6] == 1).unwrap();
        let next = parts[ac_at + 1..].iter().position(|d| d[1] == DESC_INTERFACE).unwrap() + ac_at + 1;
        let ac = &parts[ac_at + 1..next];
        let header = ac[0];
        assert_eq!((header[1], header[2], header[3], header[4]), (CS_INTERFACE, HEADER, 0x00, 0x01), "bcdADC 1.00");
        let ac_total: usize = ac.iter().map(|d| d.len()).sum();
        assert_eq!(usize::from(u16::from_le_bytes([header[5], header[6]])), ac_total, "the header's wTotalLength");
        let collection = &header[8..8 + usize::from(header[7])];
        assert_eq!(header.len(), 8 + collection.len());
        for n in collection {
            assert!(interfaces.iter().any(|d| d[2] == *n && d[5] == 1 && d[6] == 2), "streaming interface {n}");
        }
        // Each entity once, and the channels each one has.
        let mut channels = std::collections::BTreeMap::new();
        let mut sources = Vec::new();
        for d in &ac[1..] {
            assert_eq!(d[1], CS_INTERFACE);
            let id = d[3];
            assert!(!channels.contains_key(&id), "entity {id} twice");
            match d[2] {
                INPUT_TERMINAL => {
                    assert_eq!(d.len(), 12);
                    channels.insert(id, d[7]);
                    let config = u16::from_le_bytes([d[8], d[9]]);
                    assert!(config.count_ones() <= u32::from(d[7]), "spatial channels within bNrChannels");
                }
                OUTPUT_TERMINAL => {
                    assert_eq!(d.len(), 9);
                    channels.insert(id, 0);
                    sources.push((id, vec![d[7]]));
                }
                MIXER_UNIT => {
                    let pins = usize::from(d[4]);
                    let out = d[5 + pins];
                    channels.insert(id, out);
                    sources.push((id, d[5..5 + pins].to_vec()));
                }
                FEATURE_UNIT => {
                    sources.push((id, vec![d[4]]));
                    channels.insert(id, 0);
                }
                other => panic!("unknown subtype {other}"),
            }
        }
        // Sources exist, and the units' lengths fit their channels.
        let of = |id: u8| channels.get(&id).copied().unwrap_or_else(|| panic!("no entity {id}"));
        let mut resolved = channels.clone();
        for _ in 0..4 {
            for d in &ac[1..] {
                if d[2] == FEATURE_UNIT {
                    resolved.insert(d[3], resolved[&d[4]]);
                }
            }
        }
        for (id, from) in &sources {
            for s in from {
                of(*s);
                assert_ne!(s, id);
            }
        }
        for d in &ac[1..] {
            match d[2] {
                FEATURE_UNIT => {
                    let n = usize::from(d[5]);
                    let ch = usize::from(resolved[&d[4]]);
                    assert_eq!(d.len(), 7 + (ch + 1) * n, "feature unit {}: bLength for {ch} channels", d[3]);
                }
                MIXER_UNIT => {
                    let pins = usize::from(d[4]);
                    let inputs: usize = d[5..5 + pins].iter().map(|s| usize::from(resolved[s])).sum();
                    let out = usize::from(d[5 + pins]);
                    let bitmap = (inputs * out).div_ceil(8);
                    assert_eq!(d.len(), 10 + pins + bitmap, "mixer unit bLength");
                }
                _ => {}
            }
        }
        // The terminals pair up both ways.
        let assoc: Vec<(u8, u8)> = ac[1..]
            .iter()
            .filter(|d| matches!(d[2], INPUT_TERMINAL | OUTPUT_TERMINAL) && d[6] != 0)
            .map(|d| (d[3], d[6]))
            .collect();
        for (a, b) in &assoc {
            assert!(assoc.contains(&(*b, *a)), "terminal {a} pairs with {b}");
        }
        // The streaming interfaces: alt 0 empty, alt 1 with one 9-byte endpoint
        // whose packet holds a millisecond of its format, and a terminal that is a
        // USB streaming one.
        for n in collection {
            let alts: Vec<&[u8]> = interfaces.iter().copied().filter(|d| d[2] == *n).collect();
            assert_eq!((alts.len(), alts[0][3], alts[0][4], alts[1][3], alts[1][4]), (2, 0, 0, 1, 1));
            let start = parts.iter().position(|d| std::ptr::eq(*d, alts[1])).unwrap();
            let rest = &parts[start + 1..start + 5];
            assert_eq!((rest[0][1], rest[0][2], rest[0].len()), (CS_INTERFACE, AS_GENERAL, 7));
            let link = rest[0][3];
            let terminal = ac[1..].iter().find(|d| d[3] == link).unwrap();
            assert_eq!(u16::from_le_bytes([terminal[4], terminal[5]]), USB_STREAMING);
            let format = rest[1];
            assert_eq!((format[2], format[3], format.len()), (FORMAT_TYPE, 1, 8 + 3 * usize::from(format[7])));
            let ep = rest[2];
            assert_eq!((ep[1], ep.len(), ep[3] & 0x03), (DESC_ENDPOINT, 9, 0x01), "an isochronous endpoint of 9 bytes");
            let packet = usize::from(u16::from_le_bytes([ep[4], ep[5]]));
            let rate = u32::from_le_bytes([format[8], format[9], format[10], 0]);
            assert_eq!(packet, (rate / 1000) as usize * usize::from(format[4]) * usize::from(format[5]));
            assert_eq!((rest[3][1], rest[3][2], rest[3].len()), (CS_ENDPOINT, EP_GENERAL, 7));
            // The channels of the format are those of the terminal it streams.
            let terminal_channels = if terminal[2] == INPUT_TERMINAL { terminal[7] } else { resolved[&terminal[7]] };
            assert_eq!(format[4], terminal_channels);
        }
        // And the one thing Candela goes by: a terminal of the type Headset.
        let headset = ac[1..].iter().any(|d| matches!(d[2], INPUT_TERMINAL | OUTPUT_TERMINAL) && u16::from_le_bytes([d[4], d[5]]) == HEADSET);
        assert!(headset);
    }

    fn ask(d: &mut UsbHeadset, setup: [u8; 8], data: &[u8]) -> Control {
        usb::control(d, setup, data, Instant::now())
    }

    /// GET or SET of a feature unit's control on the master channel.
    fn request(kind: u8, request: u8, unit: u8, selector: u8, len: u16) -> [u8; 8] {
        let [l0, l1] = len.to_le_bytes();
        [kind, request, 0, selector, AUDIO_CONTROL, unit, l0, l1]
    }

    #[test]
    fn volumes_answer_like_a_real_feature_unit() {
        let mut d = UsbHeadset::new(0);
        let get = |d: &mut UsbHeadset, r: u8, unit: u8| match ask(d, request(0xA1, r, unit, VOLUME, 2), &[]) {
            Control::Data(v) => i16::from_le_bytes([v[0], v[1]]),
            other => panic!("{other:?}"),
        };
        assert_eq!((get(&mut d, GET_MIN, FU_SIDETONE), get(&mut d, GET_MAX, FU_SIDETONE)), (db(-30), 0));
        assert_eq!((get(&mut d, GET_RES, FU_SIDETONE), get(&mut d, GET_CUR, FU_SIDETONE)), (db(1), db(-12)));
        assert_eq!(get(&mut d, GET_RES, FU_MIC), 192, "0.75 dB");
        // Kept in range and on its steps.
        let set = |d: &mut UsbHeadset, unit: u8, v: i16| ask(d, request(0x21, SET_CUR, unit, VOLUME, 2), &v.to_le_bytes());
        assert_eq!(set(&mut d, FU_SIDETONE, db(-6) + 100), Control::Data(vec![]));
        assert_eq!(get(&mut d, GET_CUR, FU_SIDETONE), db(-6));
        set(&mut d, FU_SIDETONE, db(20));
        assert_eq!(get(&mut d, GET_CUR, FU_SIDETONE), 0);
        set(&mut d, FU_MIC, db(-40));
        assert_eq!(get(&mut d, GET_CUR, FU_MIC), db(-12));
        assert_eq!(d.state(Instant::now())["units"]["sidetone"]["volume_db"], json!(0.0));
    }

    #[test]
    fn every_set_is_recorded_with_its_time_and_reads_are_not() {
        let mut d = UsbHeadset::new(0);
        for r in [GET_CUR, GET_MIN, GET_MAX, GET_RES] {
            ask(&mut d, request(0xA1, r, FU_MIC, VOLUME, 2), &[]);
        }
        ask(&mut d, request(0xA1, GET_CUR, FU_MIC, AGC, 1), &[]);
        ask(&mut d, request(0xA1, GET_CUR, FU_SIDETONE, MUTE, 1), &[]);
        assert!(d.state(Instant::now())["sets"].as_array().unwrap().is_empty(), "looking writes nothing");
        assert_eq!(ask(&mut d, request(0x21, SET_CUR, FU_MIC, AGC, 1), &[0]), Control::Data(vec![]));
        assert_eq!(ask(&mut d, request(0x21, SET_CUR, FU_SIDETONE, MUTE, 1), &[1]), Control::Data(vec![]));
        let state = d.state(Instant::now());
        let sets = state["sets"].as_array().unwrap();
        assert_eq!(sets.len(), 2);
        assert_eq!((&sets[0]["unit"], &sets[0]["control"], &sets[0]["value"]), (&json!("microphone"), &json!("agc"), &json!(false)));
        assert_eq!((&sets[1]["unit"], &sets[1]["control"], &sets[1]["value"]), (&json!("sidetone"), &json!("mute"), &json!(true)));
        assert!(sets[1]["t"].as_f64().unwrap() >= sets[0]["t"].as_f64().unwrap());
        assert_eq!(state["units"]["microphone"]["agc"], json!(false));
        d.tell("forget").unwrap();
        assert!(d.state(Instant::now())["sets"].as_array().unwrap().is_empty());
    }

    #[test]
    fn what_a_unit_lacks_is_stalled_and_noted() {
        let mut d = UsbHeadset::new(0);
        // The sidetone has no automatic gain; a mute has no range; channel 1 has no
        // controls; unit 5 is the mixer, with none; SET_MIN isn't taken.
        for setup in [
            request(0xA1, GET_CUR, FU_SIDETONE, AGC, 1),
            request(0xA1, GET_MIN, FU_MIC, MUTE, 1),
            [0xA1, GET_CUR, 1, VOLUME, AUDIO_CONTROL, FU_MIC, 2, 0],
            request(0xA1, GET_CUR, MU_MIX, VOLUME, 2),
            request(0x21, 0x02, FU_MIC, VOLUME, 2),
            request(0x21, SET_CUR, FU_MIC, VOLUME, 1),
        ] {
            assert_eq!(ask(&mut d, setup, &[0, 0][..usize::from(setup[6])]), Control::Stall, "{setup:02x?}");
        }
        assert_eq!(d.state(Instant::now())["unknown"].as_array().unwrap().len(), 6);
        assert!(d.state(Instant::now())["sets"].as_array().unwrap().is_empty());
    }

    #[test]
    fn streaming_settings_and_isochronous_endpoints() {
        let mut d = UsbHeadset::new(1);
        assert_eq!(d.serial().as_deref(), Some("HS0002"), "a second one has its own serial number");
        assert_eq!(ask(&mut d, [0x01, 0x0B, 1, 0, PLAYBACK, 0, 0, 0], &[]), Control::Data(vec![]));
        assert_eq!(ask(&mut d, [0x81, 0x0A, 0, 0, PLAYBACK, 0, 1, 0], &[]), Control::Data(vec![1]));
        assert_eq!(ask(&mut d, [0x81, 0x0A, 0, 0, RECORDING, 0, 1, 0], &[]), Control::Data(vec![0]));
        assert_eq!(ask(&mut d, [0x01, 0x0B, 2, 0, PLAYBACK, 0, 0, 0], &[]), Control::Stall, "no alt 2");
        // The one rate there is.
        let rate = RATE.to_le_bytes();
        assert_eq!(ask(&mut d, [0x22, SET_CUR, 0, SAMPLING_FREQ, PLAYBACK_EP, 0, 3, 0], &rate[..3]), Control::Data(vec![]));
        assert_eq!(ask(&mut d, [0x22, SET_CUR, 0, SAMPLING_FREQ, PLAYBACK_EP, 0, 3, 0], &[0x44, 0xAC, 0]), Control::Stall);
        assert_eq!(ask(&mut d, [0xA2, GET_CUR, 0, SAMPLING_FREQ, RECORDING_EP, 0, 3, 0], &[]), Control::Data(rate[..3].to_vec()));
        d.isochronous(PLAYBACK_EP);
        d.isochronous(RECORDING_EP);
        d.isochronous(RECORDING_EP);
        assert_eq!(d.state(Instant::now())["iso_refused"], json!({ "playback": 1, "recording": 2 }));
        // The configuration comes from the headset, the device descriptor names its serial.
        let c = match ask(&mut d, [0x80, 0x06, 0, 2, 0, 0, 0xFF, 0x01], &[]) {
            Control::Data(c) => c,
            other => panic!("{other:?}"),
        };
        assert_eq!(c, config_descriptor());
        assert_eq!(ask(&mut d, [0x81, 0x06, 0, 0x22, 0, 0, 0xFF, 0], &[]), Control::Stall, "no HID");
    }

    #[test]
    fn its_own_buttons_change_what_it_reads() {
        let mut d = UsbHeadset::new(0);
        d.tell("mic-mute").unwrap();
        assert_eq!(ask(&mut d, request(0xA1, GET_CUR, FU_MIC, MUTE, 1), &[]), Control::Data(vec![1]));
        assert!(d.state(Instant::now())["sets"].as_array().unwrap().is_empty(), "not a SET from the PC");
        assert!(d.tell("dance").is_err());
    }
}

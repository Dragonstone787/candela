//! The Hub Pro (`1209:0001`): the made-up product of `makers/example`, so that a
//! manufacturer's package can be tried from the USB bus to its module.
//!
//! Its protocol is the example's own (`makers/example/src/hub.rs`): reports of 64 bytes
//! without report ids. `80` asks for the firmware, `81` for speeds and temperature, `A0`
//! sets colours, `A1` shows them, `A2` switches between its own lighting and Candela's,
//! `A4` sets a fan, `A5` fills the loop, `5A` keeps a colour. `B0` to `B3` write new firmware
//! into its second slot and start it: a file that begins with `HUB` and three bytes, its
//! version. The hub is silent for two seconds then, as if it restarted. Whatever else it
//! gets it keeps under `unknown`.
//!
//! Its screen is a second interface, with a bulk endpoint: `PIC`, a length and a JPEG. `C0`
//! sets its brightness (`FF`: its own picture).

use super::{FakeDevice, HidSpec, hex};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Usage page FF00, usage 01: 64 bytes in, 64 bytes out, no report numbers.
const REPORT_DESCRIPTOR: [u8; 25] = [
    0x06, 0x00, 0xFF, // Usage Page (vendor FF00)
    0x09, 0x01, // Usage (01)
    0xA1, 0x01, // Collection (Application)
    0x15, 0x00, // Logical Minimum (0)
    0x26, 0xFF, 0x00, // Logical Maximum (255)
    0x75, 0x08, // Report Size (8)
    0x95, 0x40, // Report Count (64)
    0x09, 0x02, // Usage (02)
    0x81, 0x02, // Input (Data, Var, Abs)
    0x09, 0x03, // Usage (03)
    0x91, 0x02, // Output (Data, Var, Abs)
    0xC0, // End Collection
];

pub static SPEC: HidSpec = HidSpec {
    vid: 0x1209,
    pid: 0x0001,
    // (Windows remembers per version which descriptors a device has.)
    bcd_device: 0x0200,
    manufacturer: "Example Lighting",
    product: "Hub Pro",
    serial: Some("EX0001"),
    self_powered: true,
    max_power_ma: 100,
    in_ep: 0x81,
    in_packet: 64,
    out_ep: Some((0x01, 64)),
    interval: 1,
    report_descriptor: &REPORT_DESCRIPTOR,
    bulk: Some(0x02),
};

const LEDS: usize = 120;
/// The byte that gives a fan back to the hub.
const OWN: u8 = 0xFF;
/// What comes before a picture, with its length in four bytes.
const PICTURE: &[u8] = b"PIC";
/// What the fan and the pump run at by themselves, in percent, and at 100 %, in rpm.
const BY_ITSELF: [u8; 2] = [50, 80];
const FULL_RPM: [u16; 2] = [2400, 3500];

pub struct ExampleHub {
    index: usize,
    /// Colours as they were sent, and as they were last shown.
    sent: [[[u8; 3]; LEDS]; 2],
    shown: [[[u8; 3]; LEDS]; 2],
    frames: u64,
    candela: bool,
    /// The fan's and the pump's speed as last set; `None`: the hub runs it.
    duty: [Option<u8>; 2],
    /// Every speed it got, in order, with whose it was.
    speeds: Vec<(u8, u8)>,
    kept: Option<[u8; 3]>,
    version: [u8; 3],
    /// The second slot, and which of its bytes were written.
    slot: Vec<Option<u8>>,
    /// Until when it is silent.
    restarts: Option<Instant>,
    /// The screen's brightness; `None`: it shows its own picture.
    screen: Option<u8>,
    /// The picture that comes in, with its head, and the last whole one.
    coming: Vec<u8>,
    picture: Vec<u8>,
    pictures: u64,
    unknown: Vec<String>,
}

impl ExampleHub {
    pub fn new(index: usize) -> Self {
        Self {
            index,
            sent: [[[0; 3]; LEDS]; 2],
            shown: [[[0; 3]; LEDS]; 2],
            frames: 0,
            candela: false,
            duty: [None; 2],
            speeds: Vec::new(),
            kept: None,
            version: [1, 3, 0],
            slot: Vec::new(),
            restarts: None,
            screen: None,
            coming: Vec::new(),
            picture: Vec::new(),
            pictures: 0,
            unknown: Vec::new(),
        }
    }

    fn runs_at(&self, fan: usize) -> u8 {
        self.duty[fan].unwrap_or(BY_ITSELF[fan])
    }

    fn rpm(&self, fan: usize) -> u16 {
        FULL_RPM[fan] / 100 * u16::from(self.runs_at(fan))
    }
}

impl FakeDevice for ExampleHub {
    fn spec(&self) -> &'static HidSpec {
        &SPEC
    }

    fn serial(&self) -> Option<String> {
        Some(format!("EX{:04}", self.index + 1))
    }

    fn output_report(&mut self, data: &[u8], now: Instant) -> Vec<Vec<u8>> {
        if self.restarts.is_some_and(|until| now < until) {
            return Vec::new();
        }
        let mut q = [0u8; 64];
        let n = data.len().min(64);
        q[..n].copy_from_slice(&data[..n]);
        let mut answer = vec![0u8; 64];
        answer[0] = q[0];
        match q {
            [0x80, ..] => answer[1..4].copy_from_slice(&self.version),
            [0x81, ..] => {
                for fan in 0..2 {
                    let at = 1 + 3 * fan;
                    answer[at..at + 2].copy_from_slice(&self.rpm(fan).to_be_bytes());
                    answer[at + 2] = self.runs_at(fan);
                }
                answer[7] = 31;
            }
            [0xA0, strip @ 0..=1, first, count, ..] if count <= 20 && usize::from(first) + usize::from(count) <= LEDS => {
                let colours = self.sent[usize::from(strip)][usize::from(first)..].iter_mut().zip(q[4..].chunks(3));
                colours.take(count.into()).for_each(|(led, c)| led.copy_from_slice(c));
                return Vec::new();
            }
            [0xA1, ..] => {
                self.shown = self.sent;
                self.frames += 1;
                return Vec::new();
            }
            [0xA2, on @ 0..=1, ..] => {
                self.candela = on == 1;
                return Vec::new();
            }
            [0xA4, fan @ 0..=1, speed, ..] if speed <= 100 || speed == OWN => {
                self.duty[usize::from(fan)] = (speed != OWN).then_some(speed);
                self.speeds.push((fan, speed));
                return Vec::new();
            }
            [0xC0, brightness, ..] if brightness <= 100 || brightness == OWN => {
                self.screen = (brightness != OWN).then_some(brightness);
                return Vec::new();
            }
            [0xA5, ..] => return Vec::new(),
            [0xB0, size @ ..] => {
                let size = u32::from_be_bytes([size[0], size[1], size[2], size[3]]).min(1 << 20);
                self.slot = vec![None; size as usize];
                answer[1] = 1;
            }
            [0xB1, a, b, c, d, count, ..] => {
                let at = u32::from_be_bytes([a, b, c, d]) as usize;
                let bytes = q[6..].iter().take(count.into());
                self.slot.iter_mut().skip(at).zip(bytes).for_each(|(to, b)| *to = Some(*b));
                return Vec::new();
            }
            [0xB2, ..] => {
                let whole = self.slot.iter().map(|b| b.unwrap_or(0));
                let sum = whole.fold(0u32, |sum, b| sum.rotate_left(5).wrapping_add(b.into()));
                answer[1..5].copy_from_slice(&sum.to_be_bytes());
            }
            [0xB3, ..] => {
                // One that isn't whole, or isn't for it, never starts.
                if let [Some(b'H'), Some(b'U'), Some(b'B'), Some(a), Some(b), Some(c), rest @ ..] = &self.slot[..]
                    && rest.iter().all(Option::is_some)
                {
                    self.version = [*a, *b, *c];
                }
                self.slot.clear();
                self.restarts = Some(now + Duration::from_secs(2));
                return Vec::new();
            }
            [0x5A, r, g, b, ..] => {
                self.kept = Some([r, g, b]);
                return Vec::new();
            }
            _ => {
                self.unknown.push(hex(&q[..8]));
                return Vec::new();
            }
        }
        vec![answer]
    }

    fn bulk(&mut self, data: &[u8], _: Instant) {
        self.coming.extend_from_slice(data);
        let Some((head, rest)) = self.coming.split_at_checked(PICTURE.len() + 4) else { return };
        let (begins, length) = head.split_at(PICTURE.len());
        let length = u32::from_be_bytes(length.try_into().unwrap_or_default()) as usize;
        if begins != PICTURE || rest.len() > length {
            self.unknown.push(format!("{} bytes for the screen: {}", self.coming.len(), hex(head)));
            self.coming.clear();
        } else if rest.len() == length {
            self.picture = rest.to_vec();
            self.pictures += 1;
            self.coming.clear();
        }
    }

    fn state(&self, _now: Instant) -> Value {
        let fan = |i: usize| json!({ "set": self.duty[i], "runs_at": self.runs_at(i), "rpm": self.rpm(i) });
        json!({
            "firmware": self.version.map(|n| n.to_string()).join("."),
            "slot": self.slot.iter().flatten().count(),
            "lit_by": if self.candela { "Candela" } else { "itself" },
            "frames": self.frames,
            "strips": self.shown.iter().map(|s| s.iter().map(|c| hex(c)).collect::<Vec<_>>()).collect::<Vec<_>>(),
            "fan": fan(0),
            "pump": fan(1),
            "speeds": self.speeds,
            "kept": self.kept.map(|c| hex(&c)),
            "screen": { "brightness": self.screen, "pictures": self.pictures, "bytes": self.picture.len(),
                        "jpeg": self.picture.starts_with(&[0xFF, 0xD8]) && self.picture.ends_with(&[0xFF, 0xD9]) },
            "unknown": self.unknown,
        })
    }

    fn summary(&self, _now: Instant) -> String {
        format!(
            "lit by {}, {} frames; fan {} %, pump {} %; {} pictures; {} unknown messages",
            if self.candela { "Candela" } else { "itself" },
            self.frames,
            self.runs_at(0),
            self.runs_at(1),
            self.pictures,
            self.unknown.len()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_speaks_the_examples_protocol() {
        let mut d = ExampleHub::new(0);
        let mut tell = |q: &[u8]| d.output_report(q, Instant::now());
        // As the example's practice device has it.
        assert_eq!(tell(&[0x80])[0][..4], [0x80, 1, 3, 0]);
        assert_eq!(tell(&[0x81])[0][..8], [0x81, 0x04, 0xB0, 50, 0x0A, 0xF0, 80, 31]);
        assert!(tell(&[0xA0, 1, 118, 2, 1, 2, 3, 4, 5, 6]).is_empty());
        assert!(tell(&[0xA4, 1, 40]).is_empty() && tell(&[0xA4, 0, 0xFF]).is_empty());
        let before = d.state(Instant::now());
        assert_eq!((&before["strips"][1][119], &before["pump"]["runs_at"]), (&json!("000000"), &json!(40)));
        d.output_report(&[0xA1], Instant::now());
        d.output_report(&[0xA0, 0, 119, 2], Instant::now());
        let state = d.state(Instant::now());
        assert_eq!((&state["strips"][1][119], &state["fan"]["set"]), (&json!("040506"), &Value::Null));
        assert_eq!(state["unknown"].as_array().unwrap().len(), 1, "past the strip's end");
    }

    #[test]
    fn its_screen_takes_pictures_in_any_pieces() {
        let (mut d, now) = (ExampleHub::new(0), Instant::now());
        let picture = [&b"PIC\0\0\0\x06"[..], &[0xFF, 0xD8, 1, 2, 0xFF, 0xD9]].concat();
        for pieces in [1, 5, 64] {
            picture.chunks(pieces).for_each(|p| d.bulk(p, now));
        }
        d.output_report(&[0xC0, 70], now);
        assert_eq!(d.state(now)["screen"], json!({ "brightness": 70, "pictures": 3, "bytes": 6, "jpeg": true }));
        d.bulk(b"something else", now);
        assert_eq!((d.coming.len(), d.unknown.len()), (0, 1));
    }

    #[test]
    fn it_starts_new_firmware_only_when_it_is_whole() {
        let (mut d, now) = (ExampleHub::new(0), Instant::now());
        let file = [&b"HUB\x01\x04\x02"[..], &[9; 60]].concat();
        for (parts, version) in [(1, "1.3.0"), (2, "1.4.2")] {
            assert_eq!(d.output_report(&[0xB0, 0, 0, 0, 66], now)[0][..2], [0xB0, 1]);
            for (i, part) in file.chunks(56).take(parts).enumerate() {
                d.output_report(&[&[0xB1, 0, 0, 0, 56 * i as u8, part.len() as u8], part].concat(), now);
            }
            d.output_report(&[0xB3], now);
            assert!(d.output_report(&[0x80], now).is_empty(), "it restarts");
            assert_eq!(d.state(now)["firmware"], json!(version));
            d.restarts = None;
        }
    }
}

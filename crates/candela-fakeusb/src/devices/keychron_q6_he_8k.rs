//! Keychron Q6 HE 8K with the American layout (`3434:1060`): what its keys do, and the
//! lights under them, on the raw HID interface both travel on.
//!
//! From Candela's descriptions `docs/protocols/via-keymaps.md` (the requests for the
//! keys, sections 4 and 13; the map as delivered, 4.9) and `docs/research/asus-keychron.md`
//! (the matrix, the lights and Keychron's own requests), and from what the driver
//! `keychron_qmk` says of the replies. Assumed where they say nothing, see
//! `docs/develop/fake-usb-devices.md`: the strings, `bcdDevice`, the endpoints, the exact report
//! descriptor bytes and the firmware's text.
//!
//! It has no interface that types: a key changed here is seen in the state, not in a
//! text field.

use super::{FakeDevice, HidSpec, hex};
use candela_core::keymap::demo::q6_he_8k_map;
use candela_core::keymap::{Board, Cell, Map, Spot, Turn};
use candela_core::products::keychron;
use serde_json::{Value, json};
use std::time::Instant;

const REPORT_LEN: usize = 32;

/// Usage page FF60, usage 61: 32 bytes in, 32 bytes out, no report numbers.
const REPORT_DESCRIPTOR: [u8; 25] = [
    0x06, 0x60, 0xFF, // Usage Page (vendor FF60)
    0x09, 0x61, // Usage (61)
    0xA1, 0x01, // Collection (Application)
    0x15, 0x00, // Logical Minimum (0)
    0x26, 0xFF, 0x00, // Logical Maximum (255)
    0x75, 0x08, // Report Size (8)
    0x95, 0x20, // Report Count (32)
    0x09, 0x62, // Usage (62)
    0x81, 0x02, // Input (Data, Var, Abs)
    0x09, 0x63, // Usage (63)
    0x91, 0x02, // Output (Data, Var, Abs)
    0xC0, // End Collection
];

pub static SPEC: HidSpec = HidSpec {
    vid: 0x3434,
    pid: 0x1060,
    bcd_device: 0x0100,
    manufacturer: "Keychron",
    product: "Keychron Q6 HE 8K",
    serial: None,
    self_powered: false,
    max_power_ma: 500,
    in_ep: 0x81,
    in_packet: 32,
    out_ep: Some((0x02, 32)),
    interval: 1,
    report_descriptor: &REPORT_DESCRIPTOR,
    bulk: None,
};

/// The last of the effects, which a number past the end becomes.
const LAST_EFFECT: u8 = 24;

pub struct KeychronQ6He8k {
    board: Board,
    delivered: Map,
    map: Map,
    /// The cell over each light; the knob has none.
    lights: Vec<Cell>,
    colours: Vec<[u8; 3]>,
    /// VIA's values for the lighting: brightness, effect, speed, hue and saturation.
    lighting: [[u8; 2]; 5],
    per_key_type: u8,
    /// Changes to keys, in order: the spot and its new number.
    writes: Vec<(Spot, u16)>,
    /// Requests that store the lighting, which live colours never may.
    stored_lighting: u32,
    /// Requests it doesn't answer or that Candela must never send.
    refused: Vec<Vec<u8>>,
    requests: u64,
}

impl KeychronQ6He8k {
    pub fn new(_index: usize) -> Self {
        let board = Board::of(SPEC.vid, SPEC.pid).expect("the table has the Q6 HE 8K");
        let map = q6_he_8k_map(&board);
        let lights: Vec<Cell> = keychron::keys(keychron::Layout::Ansi)
            .iter()
            .filter(|k| (k.row, k.col) != keychron::KNOB)
            .map(|k| Cell { row: k.row, col: k.col })
            .collect();
        Self {
            colours: vec![[0; 3]; lights.len()],
            lights,
            delivered: map.clone(),
            map,
            board,
            lighting: [[180, 0], [7, 0], [128, 0], [0, 255], [0, 0]],
            per_key_type: 0,
            writes: Vec::new(),
            stored_lighting: 0,
            refused: Vec::new(),
            requests: 0,
        }
    }

    /// The reply: the request with the answers filled in, or FF in front of what the
    /// firmware doesn't know.
    fn answer(&mut self, q: &[u8; REPORT_LEN]) -> [u8; REPORT_LEN] {
        let mut r = *q;
        let key = Spot::Key { layer: q[1], cell: Cell { row: q[2], col: q[3] } };
        let turn = if q[3] == 0 { Turn::Left } else { Turn::Right };
        let knob = Spot::Knob { layer: q[1], knob: q[2], turn };
        match (q[0], q[1]) {
            (0x01, _) => r[1..3].copy_from_slice(&[0x00, 0x0C]),
            // Which keys are held: none. Each row takes three bytes; a row that isn't
            // there leaves the request as it was.
            (0x02, 0x03) => {
                let rows = usize::from(self.board.rows.saturating_sub(q[2]));
                r[3..(3 + 3 * rows).min(REPORT_LEN)].fill(0);
            }
            (0x04, _) => r[4..6].copy_from_slice(&self.map.get(key).unwrap_or(0).to_be_bytes()),
            (0x14, _) => r[4..6].copy_from_slice(&self.map.get(knob).unwrap_or(0).to_be_bytes()),
            (0x05 | 0x15, _) => {
                let (at, to) = (if q[0] == 0x05 { key } else { knob }, u16::from_be_bytes([q[4], q[5]]));
                self.map.set(at, to);
                self.writes.push((at, to));
            }
            (0x07, 0x03) if (1..=4).contains(&q[2]) => {
                let v = &mut self.lighting[usize::from(q[2]) - 1];
                *v = [q[3], q[4]];
                if q[2] == 2 {
                    v[0] = v[0].min(LAST_EFFECT);
                }
            }
            (0x08, 0x03) if (1..=4).contains(&q[2]) => {
                r[3..5].copy_from_slice(&self.lighting[usize::from(q[2]) - 1]);
            }
            (0x09, _) => self.stored_lighting += 1,
            (0x0C, _) => r[1] = 16,
            (0x11, _) => r[1] = self.map.layers,
            (0x12, _) => {
                let (from, n) = (usize::from(u16::from_be_bytes([q[1], q[2]])), usize::from(q[3]).min(28));
                let bytes: Vec<u8> = self.map.keys.iter().flat_map(|n| n.to_be_bytes()).skip(from).take(n).collect();
                r[4..4 + bytes.len()].copy_from_slice(&bytes);
            }
            (0xA0, _) => r[1..4].copy_from_slice(&[0x02, 0x00, 0x02]),
            (0xA1, _) => {
                let text = b"v1.0.0 pretend";
                r[1..].fill(0);
                r[1..=text.len()].copy_from_slice(text);
            }
            (0xA2, _) => r[1..4].copy_from_slice(&[0x00, 0x01, 0x02]),
            // Windows' base layer is the one in use.
            (0xA3, _) => r[1..3].copy_from_slice(&[2, 0]),
            (0xA8, sub) => self.per_key(sub, q, &mut r),
            _ => {
                r[0] = 0xFF;
                self.refused.push(q.to_vec());
            }
        }
        r
    }

    /// Keychron's requests for the light under each key; byte 2 of the reply is 0 when
    /// all is well.
    fn per_key(&mut self, sub: u8, q: &[u8; REPORT_LEN], r: &mut [u8; REPORT_LEN]) {
        let (first, n) = (usize::from(q[2]), usize::from(q[3]).min(9));
        r[2] = 0;
        match sub {
            0x01 => r[3..5].copy_from_slice(&[1, 0]),
            0x02 => self.stored_lighting += 1,
            0x05 => r[3] = self.lights.len() as u8,
            0x06 if q[2] < self.board.rows => {
                for (i, at) in self.lights.iter().enumerate().filter(|(_, at)| at.row == q[2]) {
                    r[3 + usize::from(at.col)] = i as u8;
                }
            }
            0x07 => r[3] = self.per_key_type,
            0x08 => self.per_key_type = q[2],
            0x09 if first + n <= self.colours.len() => {
                for (i, c) in self.colours[first..first + n].iter().enumerate() {
                    r[3 + 3 * i..6 + 3 * i].copy_from_slice(c);
                }
            }
            0x0A if first + n <= self.colours.len() => {
                for (i, c) in self.colours[first..first + n].iter_mut().enumerate() {
                    c.copy_from_slice(&q[4 + 3 * i..7 + 3 * i]);
                }
            }
            _ => {
                r[2] = 1;
                self.refused.push(q.to_vec());
            }
        }
    }

    /// What isn't as delivered.
    fn changed(&self) -> Vec<Value> {
        let cells = (0..self.map.layers).flat_map(|layer| {
            let press = Cell { row: keychron::KNOB.0, col: keychron::KNOB.1 };
            let keys = self.lights.iter().copied().chain([press]).map(move |cell| Spot::Key { layer, cell });
            keys.chain([Turn::Left, Turn::Right].map(move |turn| Spot::Knob { layer, knob: 0, turn }))
        });
        cells
            .filter(|at| self.map.get(*at) != self.delivered.get(*at))
            .map(|at| {
                let number = |m: &Map| m.get(at).map(|n| format!("{n:04X}"));
                json!({ "at": at.to_string(), "was": number(&self.delivered), "is": number(&self.map) })
            })
            .collect()
    }
}

impl FakeDevice for KeychronQ6He8k {
    fn spec(&self) -> &'static HidSpec {
        &SPEC
    }

    fn output_report(&mut self, data: &[u8], _now: Instant) -> Vec<Vec<u8>> {
        let mut q = [0; REPORT_LEN];
        let n = data.len().min(REPORT_LEN);
        q[..n].copy_from_slice(&data[..n]);
        self.requests += 1;
        vec![self.answer(&q).to_vec()]
    }

    fn state(&self, _now: Instant) -> Value {
        json!({
            "requests": self.requests,
            "changed": self.changed(),
            "writes": self.writes.iter().map(|(at, n)| json!({ "at": at.to_string(), "to": format!("{n:04X}") })).collect::<Vec<_>>(),
            "lighting": {
                "brightness": self.lighting[0][0],
                "effect": self.lighting[1][0],
                "colours": self.colours.iter().map(|c| hex(c)).collect::<Vec<_>>(),
                "stored": self.stored_lighting,
            },
            "refused": self.refused.iter().map(|q| hex(q)).collect::<Vec<_>>(),
        })
    }

    fn summary(&self, _now: Instant) -> String {
        format!(
            "{} keys changed by {} writes; {} requests, {} refused; lighting stored {} times",
            self.changed().len(),
            self.writes.len(),
            self.requests,
            self.refused.len(),
            self.stored_lighting
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(d: &mut KeychronQ6He8k, q: &[u8]) -> Vec<u8> {
        d.output_report(q, Instant::now()).remove(0)
    }

    #[test]
    fn a_key_is_read_changed_and_read_again() {
        let mut d = KeychronQ6He8k::new(0);
        assert_eq!(ask(&mut d, &[0x01])[..3], [0x01, 0x00, 0x0C]);
        assert_eq!(ask(&mut d, &[0x11])[1], 4);
        let y = Spot::Key { layer: 2, cell: Cell { row: 2, col: 6 } };
        let before = d.map.get(y).unwrap().to_be_bytes();
        assert_eq!(ask(&mut d, &[0x04, 2, 2, 6])[4..6], before);
        assert_eq!(ask(&mut d, &[0x05, 2, 2, 6, 0x07, 0x68])[..6], [0x05, 2, 2, 6, 0x07, 0x68]);
        assert_eq!(ask(&mut d, &[0x04, 2, 2, 6])[4..6], [0x07, 0x68]);
        let state = d.state(Instant::now());
        assert_eq!((state["changed"].as_array().unwrap().len(), &state["writes"][0]["to"]), (1, &json!("0768")));
        assert_eq!(state["refused"], json!([]));
    }

    #[test]
    fn every_light_is_under_one_key_and_a_reset_is_noted() {
        let mut d = KeychronQ6He8k::new(0);
        assert_eq!(ask(&mut d, &[0xA8, 0x05])[2..4], [0, 108]);
        let mut lights: Vec<u8> = Vec::new();
        for row in 0..6 {
            let mut q = [0xFF; REPORT_LEN];
            q[..3].copy_from_slice(&[0xA8, 0x06, row]);
            lights.extend(ask(&mut d, &q)[3..].iter().filter(|l| **l != 0xFF));
        }
        lights.sort_unstable();
        assert_eq!(lights, (0..108).collect::<Vec<u8>>());
        assert_eq!(ask(&mut d, &[0x06])[0], 0xFF);
        assert_eq!(d.state(Instant::now())["refused"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn report_descriptor_is_25_bytes() {
        assert_eq!(SPEC.report_descriptor.len(), 25);
    }
}

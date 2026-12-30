//! MSI MEG Coreliquid S360 (`0db0:6a05`), its pump and fan controller: readings, and
//! the five blocks that set its speeds.
//!
//! From Candela's description `docs/protocols/msi-coreliquid.md`: the ids, the usage
//! page and the reports (sections 2 and 3), the status, the blocks and the modes
//! (section 4), the model number (section 0), how fast a duty moves. Assumed where it
//! says nothing, see `docs/develop/fake-usb-devices.md`: strings, endpoints, power, the exact report
//! descriptor bytes, how speeds and temperature follow the duties.
//!
//! `/do/<device>/…` ([`FakeDevice::tell`]): `quiet` (it answers nothing from then on),
//! `answer` (it does again), `lose-<n>` (its next n answers get lost), `liquid-<°C>`.

use super::{FakeDevice, HidSpec, hex};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Instant;

/// Usage page 0001, usage 0000 (section 2); the reports `D0` and `01`, 63 bytes after
/// the id, both ways.
const REPORT_DESCRIPTOR: [u8; 36] = [
    0x05, 0x01, // Usage Page (0001)
    0x09, 0x00, // Usage (0000)
    0xA1, 0x01, // Collection (Application)
    0x15, 0x00, // Logical Minimum (0)
    0x26, 0xFF, 0x00, // Logical Maximum (255)
    0x75, 0x08, // Report Size (8)
    0x95, 0x3F, // Report Count (63)
    0x85, 0xD0, // Report ID (D0)
    0x09, 0x01, // Usage (01)
    0x81, 0x02, // Input (Data, Var, Abs)
    0x09, 0x01, // Usage (01)
    0x91, 0x02, // Output (Data, Var, Abs)
    0x85, 0x01, // Report ID (01)
    0x09, 0x01, // Usage (01)
    0x81, 0x02, // Input (Data, Var, Abs)
    0x09, 0x01, // Usage (01)
    0x91, 0x02, // Output (Data, Var, Abs)
    0xC0, // End Collection
];

pub static SPEC: HidSpec = HidSpec {
    vid: 0x0DB0,
    pid: 0x6A05,
    bcd_device: 0x0100,
    manufacturer: "MSI",
    product: "MEG CORELIQUID S360",
    serial: None,
    self_powered: true,
    max_power_ma: 100,
    in_ep: 0x81,
    in_packet: 64,
    out_ep: Some((0x01, 64)),
    interval: 1,
    report_descriptor: &REPORT_DESCRIPTOR,
    bulk: None,
};

const LEN: usize = 64;
const SLOTS: usize = 5;
const NAMES: [&str; SLOTS] = ["radiator 1", "radiator 2", "radiator 3", "pump cap", "pump"];
/// Mode 4, the state after power-on (section 4.2; the radiator fans are one group).
const POWER_ON: [f32; SLOTS] = [60.0, 60.0, 60.0, 50.0, 100.0];
/// Points a second a duty moves by: about 4 in 3 s.
const PACE: f32 = 4.0 / 3.0;
/// rpm at 100 %.
const FULL: [f32; SLOTS] = [2000.0, 0.0, 0.0, 4300.0, 3400.0];

/// A mode and the four values the cooler keeps.
type Block = [u8; 5];

pub struct CoreliquidS360 {
    duties: [Block; SLOTS],
    temperatures: [Block; SLOTS],
    /// The first half of a setup, until the second one is there.
    half: Option<[Block; SLOTS]>,
    now: [f32; SLOTS],
    moved: Option<Instant>,
    liquid: u8,
    quiet: bool,
    lose: u32,
    lost: u32,
    setups: u32,
    /// Messages section 0 rules out for this cooler, and those nobody described.
    forbidden: BTreeMap<String, u32>,
    unknown: BTreeMap<String, u32>,
}

fn blocks(m: &[u8]) -> [Block; SLOTS] {
    std::array::from_fn(|slot| std::array::from_fn(|n| m[2 + slot * 8 + n]))
}

fn answer(head: [u8; 2], blocks: &[Block; SLOTS]) -> Vec<u8> {
    let mut r = vec![0; LEN];
    r[..2].copy_from_slice(&head);
    for (slot, b) in blocks.iter().enumerate() {
        r[2 + slot * 8..][..5].copy_from_slice(b);
    }
    r
}

impl CoreliquidS360 {
    /// As it is after power-on.
    pub fn new(_index: usize) -> Self {
        Self {
            duties: [[4, 0, 0, 0, 0]; SLOTS],
            temperatures: [[4, 0, 0, 0, 0]; SLOTS],
            half: None,
            now: POWER_ON,
            moved: None,
            liquid: 34,
            quiet: false,
            lose: 0,
            lost: 0,
            setups: 0,
            forbidden: BTreeMap::new(),
            unknown: BTreeMap::new(),
        }
    }

    /// What each slot is told to run at. Its own curves and those that follow a fed
    /// temperature count as 50 %.
    fn wanted(&self) -> [f32; SLOTS] {
        std::array::from_fn(|slot| match self.duties[slot] {
            [4, ..] => POWER_ON[slot],
            [3, a, b, c, d] if [b, c, d] == [a; 3] => a.into(),
            _ => 50.0,
        })
    }

    fn step(&mut self, now: Instant) {
        let most = self.moved.replace(now).map_or(0.0, |t| {
            now.saturating_duration_since(t).as_secs_f32() * PACE
        });
        let wanted = self.wanted();
        for (is, want) in self.now.iter_mut().zip(wanted) {
            *is += (want - *is).clamp(-most, most);
        }
    }

    fn status(&self) -> Vec<u8> {
        let mut r = vec![0; LEN];
        r[..2].copy_from_slice(&[0xD0, 0x31]);
        for slot in 0..SLOTS {
            let rpm = (FULL[slot] * self.now[slot] / 100.0) as u16;
            r[2 + 2 * slot..][..2].copy_from_slice(&rpm.to_le_bytes());
            // One group of radiator fans, told on the first slot.
            r[22 + 2 * slot] = if matches!(slot, 1 | 2) {
                0
            } else {
                self.now[slot].round() as u8
            };
        }
        (r[14], r[15], r[16], r[18]) = (self.liquid, 5, 125, 125);
        r
    }

    fn reply(&mut self, m: &[u8]) -> Option<Vec<u8>> {
        let note = |map: &mut BTreeMap<String, u32>| *map.entry(hex(&m[..2])).or_default() += 1;
        match m[..2] {
            [0x01, 0xB1 | 0xB0] => {
                let mut r = vec![0xCC; LEN];
                r[..3].copy_from_slice(&[0x01, 0x5A, if m[1] == 0xB1 { 0x30 } else { 0x01 }]);
                Some(r)
            }
            [0xD0, 0x31] => Some(self.status()),
            [0xD0, 0x32] => Some(answer([0xD0, 0x32], &self.duties)),
            // The same head as the answer to `32`.
            [0xD0, 0x33] => Some(answer([0xD0, 0x32], &self.temperatures)),
            [0xD0, 0x40] => {
                self.half = Some(blocks(m));
                None
            }
            [0xD0, 0x41] => {
                if let Some(duties) = self.half.take() {
                    (self.duties, self.temperatures) = (duties, blocks(m));
                    self.setups += 1;
                }
                None
            }
            [0xD0, 0x85] => {
                note(&mut self.forbidden);
                None
            }
            _ => {
                note(&mut self.unknown);
                None
            }
        }
    }
}

impl FakeDevice for CoreliquidS360 {
    fn spec(&self) -> &'static HidSpec {
        &SPEC
    }

    fn output_report(&mut self, data: &[u8], now: Instant) -> Vec<Vec<u8>> {
        self.step(now);
        let mut m = data.to_vec();
        m.resize(LEN, 0);
        let Some(r) = self.reply(&m) else {
            return Vec::new();
        };
        if self.quiet || self.lose > 0 {
            self.lose = self.lose.saturating_sub(1);
            self.lost += 1;
            return Vec::new();
        }
        vec![r]
    }

    fn tell(&mut self, what: &str) -> Result<(), String> {
        let number = |s: &str| s.parse::<u8>().map_err(|e| format!("{what}: {e}"));
        match what.split_once('-') {
            None if what == "quiet" => self.quiet = true,
            None if what == "answer" => (self.quiet, self.lose) = (false, 0),
            Some(("lose", n)) => self.lose = number(n)?.into(),
            Some(("liquid", n)) => self.liquid = number(n)?,
            _ => {
                return Err(format!(
                    "{what}: it knows quiet, answer, lose-<n> and liquid-<°C>"
                ));
            }
        }
        Ok(())
    }

    fn state(&self, now: Instant) -> Value {
        let mut at = Self {
            half: None,
            forbidden: BTreeMap::new(),
            unknown: BTreeMap::new(),
            ..*self
        };
        at.step(now);
        let slots: Vec<Value> = (0..SLOTS)
            .map(|s| json!({ "name": NAMES[s], "mode": self.duties[s][0], "values": self.duties[s][1..], "duty": at.now[s] }))
            .collect();
        json!({
            "slots": slots, "liquid": self.liquid, "quiet": self.quiet, "answers_lost": self.lost,
            "setups": self.setups, "forbidden": self.forbidden, "unknown": self.unknown,
        })
    }

    fn summary(&self, now: Instant) -> String {
        let s = self.state(now);
        let mut out = format!(
            "  liquid {} °C, {} setups, {} answers lost\n",
            s["liquid"], s["setups"], s["answers_lost"]
        );
        for slot in s["slots"].as_array().into_iter().flatten() {
            out += &format!(
                "  {}: mode {}, {}, now {} %\n",
                slot["name"], slot["mode"], slot["values"], slot["duty"]
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn message(head: &[u8]) -> Vec<u8> {
        let mut m = head.to_vec();
        m.resize(LEN, 0);
        m
    }

    /// The setup of section 0's first golden packet: 50 %, 40 %, 60 %.
    fn setup(second: u8) -> Vec<u8> {
        let mut m = message(&[0xD0, second]);
        for (slot, duty) in [50, 50, 50, 40, 60].into_iter().enumerate() {
            m[2 + slot * 8] = 3;
            m[3 + slot * 8..10 + slot * 8].fill(if second == 0x40 { duty } else { 0 });
        }
        m
    }

    #[test]
    fn it_answers_as_described() {
        let (mut d, t) = (CoreliquidS360::new(0), Instant::now());
        let mut ask = |head: &[u8]| d.output_report(&message(head), t);
        assert_eq!(ask(&[0x01, 0xB1])[0][..4], [0x01, 0x5A, 0x30, 0xCC]);
        let s = ask(&[0xD0, 0x31]).remove(0);
        assert_eq!(
            (s.len(), s[14], s[22], s[28], s[30]),
            (LEN, 34, 60, 50, 100)
        );
        assert_eq!(
            ask(&[0xD0, 0x32])[0][..11],
            [0xD0, 0x32, 4, 0, 0, 0, 0, 0, 0, 0, 4]
        );
        assert!(d.output_report(&setup(0x40), t).is_empty());
        assert_eq!(
            d.output_report(&message(&[0xD0, 0x32]), t)[0][2],
            4,
            "only half of it"
        );
        assert!(d.output_report(&setup(0x41), t).is_empty());
        let kept = d.output_report(&message(&[0xD0, 0x32]), t).remove(0);
        assert_eq!(kept[2..12], [3, 50, 50, 50, 50, 0, 0, 0, 3, 50]);
        assert_eq!(kept[34..40], [3, 60, 60, 60, 60, 0]);
        // The question for the temperatures gets the same head.
        assert_eq!(
            d.output_report(&message(&[0xD0, 0x33]), t)[0][..4],
            [0xD0, 0x32, 3, 0]
        );
        // 4 points in 3 s.
        let later = d
            .output_report(&message(&[0xD0, 0x31]), t + Duration::from_secs(15))
            .remove(0);
        assert_eq!((later[22], later[30]), (50, 80));
    }

    #[test]
    fn answers_get_lost_as_told() {
        let (mut d, t) = (CoreliquidS360::new(0), Instant::now());
        d.tell("lose-2").unwrap();
        let mut answers = |n: usize| {
            (0..n)
                .map(|_| d.output_report(&message(&[0xD0, 0x31]), t).len())
                .sum::<usize>()
        };
        assert_eq!(answers(5), 3);
        d.tell("quiet").unwrap();
        assert!(
            d.output_report(&setup(0x40), t).is_empty()
                && d.output_report(&setup(0x41), t).is_empty()
        );
        assert!(d.output_report(&message(&[0xD0, 0x31]), t).is_empty());
        d.tell("answer").unwrap();
        d.tell("liquid-61").unwrap();
        assert_eq!(d.output_report(&message(&[0xD0, 0x31]), t)[0][14], 61);
        assert_eq!(
            d.state(t)["slots"][4]["mode"],
            3,
            "it took the setup all the same"
        );
        assert!(d.tell("dance").is_err() && d.tell("lose-many").is_err());
        d.output_report(&message(&[0xD0, 0x85]), t);
        assert_eq!(d.state(t)["forbidden"]["d085"], 1);
    }
}

//! The messages of the Ryujin coolers (sections 3 to 6 of
//! `docs/protocols/asus-ryujin.md`), and the only ones that may go out
//! ([`allowed`]).

use crate::laptop_usb::refused;

/// The one report, both ways.
pub(super) const ID: u8 = 0xEC;
/// A report with its id.
pub(super) const LEN: usize = 65;
pub(super) type Message = [u8; LEN];

/// The lowest duty the pump gets from Candela (section 8).
pub(super) const PUMP_FLOOR: u8 = 30;

/// The two layouts of the status, and what may be set (section 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Generation {
    /// Read only: nobody knows whether it stores a duty.
    Two,
    Three,
}

/// The questions, by their command byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    Firmware,
    Status,
    Duties,
    /// The Ryujin II's fan box.
    BoxSpeeds,
    BoxDuty,
}

impl Ask {
    fn command(self) -> u8 {
        match self {
            Ask::Firmware => 0x82,
            Ask::Status => 0x99,
            Ask::Duties => 0x9A,
            Ask::BoxSpeeds => 0xA0,
            Ask::BoxDuty => 0xA1,
        }
    }

    pub(super) fn message(self) -> Message {
        message(&[ID, self.command()])
    }

    /// How its answer starts: the command without its highest bit.
    pub(super) fn head(self) -> [u8; 2] {
        [ID, self.command() & 0x7F]
    }
}

/// How the answer to a set message starts: as the one to [`Ask::Duties`] does, with
/// zeros where that has the duties. While a set message waits for it, any answer so
/// begun is this one.
pub(super) const SET: [u8; 2] = [ID, 0x1A];

/// Who drives the pump, and both duties in percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Duties {
    /// USB, not the motherboard's header.
    pub usb: bool,
    pub pump: u8,
    pub fan: u8,
}

impl Duties {
    pub(super) fn message(self) -> Message {
        let [id, set] = SET;
        message(&[id, set, u8::from(self.usb), self.pump, self.fan])
    }
}

fn message(bytes: &[u8]) -> Message {
    let mut m = [0; LEN];
    m[..bytes.len()].copy_from_slice(bytes);
    m
}

/// The allow-list. Duties go to a Ryujin III only, and a pump that USB drives never
/// gets less than [`PUMP_FLOOR`]; while the header drives it, its duty in the
/// message is the one the cooler reported and changes nothing.
pub(super) fn allowed(m: &[u8], generation: Generation) -> Result<(), String> {
    let mut asks = vec![Ask::Firmware, Ask::Status, Ask::Duties];
    if generation == Generation::Two {
        asks.extend([Ask::BoxSpeeds, Ask::BoxDuty]);
    }
    let known = asks.iter().any(|a| m == a.message())
        || (generation == Generation::Three && m.len() == LEN && {
            let d = Duties {
                usb: m[2] == 1,
                pump: m[3],
                fan: m[4],
            };
            let floor = if d.usb { PUMP_FLOOR } else { 0 };
            m == d.message() && (floor..=100).contains(&d.pump) && d.fan <= 100
        });
    known
        .then_some(())
        .ok_or_else(|| refused(m, "no question and no duty of a Ryujin III"))
}

/// Speeds from here on are wrong readings.
const RPM_WRONG: u16 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Status {
    /// °C.
    pub liquid: f64,
    pub pump: u16,
    pub fan: u16,
}

/// The little-endian number at `at`, if it can be a speed.
fn rpm(r: &[u8], at: usize) -> Option<u16> {
    let n = u16::from_le_bytes([*r.get(at)?, *r.get(at + 1)?]);
    (n < RPM_WRONG).then_some(n)
}

/// `None` also when the liquid isn't between 0 and 100 °C: the wrong generation's
/// layout reads as 0.0.
pub(super) fn status(generation: Generation, r: &[u8]) -> Option<Status> {
    let (liquid, pump, fan) = match generation {
        Generation::Two => (3, 5, 7),
        Generation::Three => (5, 7, 10),
    };
    let t = f64::from(*r.get(liquid)?) + f64::from((*r.get(liquid + 1)?).min(9)) / 10.0;
    (t > 0.0 && t <= 100.0).then_some(Status {
        liquid: t,
        pump: rpm(r, pump)?,
        fan: rpm(r, fan)?,
    })
}

/// The answer to [`Ask::Duties`]. Zeros are real duties here (header, 0 %, 0 %): which
/// question is open tells it from a set message's answer, not its bytes (question 10).
pub(super) fn duties(r: &[u8]) -> Option<Duties> {
    let values = r.get(3..6)?;
    let real = values[0] <= 1 && values[1] <= 100 && values[2] <= 100;
    real.then(|| Duties {
        usb: values[0] == 1,
        pump: values[1],
        fan: values[2],
    })
}

/// The speeds of the box's fans 1 to 4.
pub(super) fn box_speeds(r: &[u8]) -> Option<[u16; 4]> {
    Some([rpm(r, 5)?, rpm(r, 7)?, rpm(r, 9)?, rpm(r, 3)?])
}

/// Fifteen characters.
pub(super) fn firmware(r: &[u8]) -> Option<String> {
    let text: String = r
        .get(3..18)?
        .iter()
        .map(|&b| char::from(b))
        .take_while(char::is_ascii_graphic)
        .collect();
    (!text.is_empty()).then_some(text)
}

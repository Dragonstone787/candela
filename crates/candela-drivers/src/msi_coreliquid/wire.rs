//! The messages of the Coreliquid coolers' controller (sections 0, 0.1, 3 and 4 of
//! `docs/protocols/msi-coreliquid.md`), and the only ones that may go out
//! ([`allowed`]).

use crate::laptop_usb::refused;

/// The report every message but the model question uses, and that one's.
pub(super) const ID: u8 = 0xD0;
pub(super) const MODEL_ID: u8 = 0x01;
/// A report with its id.
pub(super) const LEN: usize = 64;
pub(super) type Message = [u8; LEN];

pub(super) const STATUS: [u8; 2] = [ID, 0x31];
pub(super) const SETUP: [u8; 2] = [ID, 0x32];
const DUTIES: [u8; 2] = [ID, 0x40];
const TEMPERATURES: [u8; 2] = [ID, 0x41];
const FEED: [u8; 2] = [ID, 0x85];
/// How the answer to [`model_question`] starts, and what fills it up after the
/// model's number.
pub(super) const MODEL_ANSWER: [u8; 2] = [MODEL_ID, 0x5A];
const FILLER: u8 = 0xCC;

/// Radiator fans 1 to 3, the fan in the pump cap, the pump.
pub(super) const SLOTS: usize = 5;
pub(super) const PUMP: usize = 4;

/// Where the block of a slot starts, and how long it is.
const FIRST: usize = 2;
const BLOCK: usize = 8;
/// A mode byte and seven values, of which the cooler keeps four.
const VALUES: usize = 7;
const KEPT: usize = 4;
const MODE_CURVE: u8 = 3;
const MODE_CONSTANT: u8 = 4;

/// The lowest duty of a slot (section 0).
pub(super) const fn floor(slot: usize) -> u8 {
    if slot == PUMP { 60 } else { 20 }
}

/// What the slots run at in the state after power-on. Known from the S360 alone, and
/// taken for the others too (question 16).
pub(super) const POWER_ON: [u8; SLOTS] = [60, 60, 60, 50, 100];

/// What a cooler may be sent besides the questions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum May {
    /// Nothing: it is only read.
    Read,
    /// Setups.
    Set,
    /// Setups, and the temperature of [`feed`] right after one in the state after
    /// power-on: a K360 (question 24).
    SetAndFeed,
}

/// What Candela sets a slot to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Run {
    /// One duty at every temperature.
    Fixed(u8),
    /// The state after power-on: constant, the pump at 100 %.
    PowerOn,
}

impl Run {
    pub(super) const FULL: Self = Self::Fixed(100);
}

/// A slot's block as read back: the mode and the four values the cooler keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Block {
    mode: u8,
    values: [u8; KEPT],
}

impl Block {
    /// Whether the slot runs as told (section 0).
    pub(super) fn is(self, run: Run) -> bool {
        match run {
            Run::Fixed(d) => self.mode == MODE_CURVE && self.values == [d; KEPT],
            Run::PowerOn => self.mode == MODE_CONSTANT,
        }
    }

    /// Whether Candela may have set the slot: it sends no real curve and no mode that
    /// follows a temperature.
    pub(super) fn may_be_ours(self) -> bool {
        self.mode == MODE_CONSTANT || (self.mode == MODE_CURVE && self.is_flat())
    }

    /// Whether this is no setup but, most likely, the answer to a question for the
    /// temperatures while the cooler has a setup of Candela's.
    pub(super) fn may_be_temperatures(self, slot: usize) -> bool {
        self.mode == MODE_CURVE && self.is_flat() && self.values[0] < floor(slot)
    }

    fn is_flat(self) -> bool {
        self.values == [self.values[0]; KEPT]
    }

    /// What a slot nobody chose gets: the state after power-on stays, anything that
    /// depends on a temperature fed to the cooler becomes the duty it runs at now. So
    /// does a flat curve below the floor: the answer to another program's question for
    /// the temperatures looks like that when the cooler has a setup of Candela's.
    pub(super) fn keep(self, slot: usize, now: u8) -> Run {
        let duty = match self.mode {
            MODE_CONSTANT => return Run::PowerOn,
            MODE_CURVE if self.is_flat() && !self.may_be_temperatures(slot) => self.values[0],
            _ => now,
        };
        Run::Fixed(duty.clamp(floor(slot), 100))
    }
}

pub(super) fn blocks(r: &[u8]) -> Option<[Block; SLOTS]> {
    let mut out = [Block::default(); SLOTS];
    for (slot, b) in out.iter_mut().enumerate() {
        let raw = r.get(FIRST + slot * BLOCK..)?.get(..=KEPT)?;
        b.mode = raw[0];
        b.values.copy_from_slice(&raw[1..]);
    }
    Some(out)
}

pub(super) fn question(head: [u8; 2]) -> Message {
    let mut m = [0; LEN];
    m[..2].copy_from_slice(&head);
    m
}

pub(super) fn model_question() -> Message {
    let mut m = [FILLER; LEN];
    m[..2].copy_from_slice(&[MODEL_ID, 0xB1]);
    m
}

/// The model's number, if `r` is an answer to [`model_question`] to its last byte.
pub(super) fn model(r: &[u8]) -> Option<u8> {
    let r = r.get(..LEN)?;
    let whole = r[..2] == MODEL_ANSWER && r[3..].iter().all(|&b| b == FILLER);
    whole.then(|| r[2])
}

/// The two messages of a setup: the duties, then the temperatures.
pub(super) fn setup(runs: &[Run; SLOTS]) -> [Message; 2] {
    let (mut duties, mut temperatures) = (question(DUTIES), question(TEMPERATURES));
    for (slot, run) in runs.iter().enumerate() {
        let at = FIRST + slot * BLOCK;
        let mode = match *run {
            Run::Fixed(duty) => {
                duties[at + 1..=at + VALUES].fill(duty.clamp(floor(slot), 100));
                MODE_CURVE
            }
            Run::PowerOn => MODE_CONSTANT,
        };
        (duties[at], temperatures[at]) = (mode, mode);
    }
    [duties, temperatures]
}

/// What follows the state after power-on on a K360, as the public driver sends it
/// after a change of mode (question 24): 100 °C, no clock. Nothing in that state
/// follows it.
pub(super) fn feed() -> Message {
    let mut m = question(FEED);
    m[4] = 100;
    m
}

/// The allow-list. The two setup messages only for a cooler whose speeds may be set,
/// and only in the forms of section 0: nothing that follows a temperature, nothing
/// below a floor. A temperature only for a K360, only [`feed`], and only right after
/// `last`, the message before it, gave every slot the state after power-on.
pub(super) fn allowed(m: &[u8], may: May, last: &[u8]) -> Result<(), String> {
    let [_, power_on] = setup(&[Run::PowerOn; SLOTS]);
    let known = m == question(STATUS)
        || m == question(SETUP)
        || m == model_question()
        || (may != May::Read && is_setup(m))
        || (may == May::SetAndFeed && m == feed() && last == power_on);
    known
        .then_some(())
        .ok_or_else(|| refused(m, "no question and no fixed duty"))
}

fn is_setup(m: &[u8]) -> bool {
    let end = FIRST + SLOTS * BLOCK;
    if m.len() != LEN || m[end..].iter().any(|&b| b != 0) {
        return false;
    }
    let duties = m[..2] == DUTIES;
    if !duties && m[..2] != TEMPERATURES {
        return false;
    }
    m[FIRST..end].chunks(BLOCK).enumerate().all(|(slot, b)| {
        let same = b[2..].iter().all(|&v| v == b[1]);
        let lawful = if duties && b[0] == MODE_CURVE {
            (floor(slot)..=100).contains(&b[1])
        } else {
            b[1] == 0
        };
        matches!(b[0], MODE_CURVE | MODE_CONSTANT) && same && lawful
    })
}

/// What the status message tells (section 4.1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Status {
    /// `None` when it can't be true, which says nothing about the fan.
    pub rpm: [Option<u16>; SLOTS],
    pub duty: [u8; SLOTS],
    /// °C; `None` when it can't be true.
    pub liquid: Option<f64>,
    /// Optional probes, °C.
    pub probes: [Option<u8>; 2],
}

/// Speeds from here on are wrong readings.
const RPM_WRONG: u16 = 10_000;

pub(super) fn status(r: &[u8]) -> Option<Status> {
    if r.len() < 32 || r[..2] != STATUS {
        return None;
    }
    let word = |at: usize| u16::from_le_bytes([r[at], r[at + 1]]);
    let mut duty: [u8; SLOTS] = std::array::from_fn(|n| r[22 + 2 * n].min(100));
    // The radiator fans can be one group, which tells its duty on the first slot only.
    for slot in 1..3 {
        if duty[slot] == 0 {
            duty[slot] = duty[0];
        }
    }
    let liquid = f64::from(r[14]) + f64::from(r[15].min(9)) / 10.0;
    Some(Status {
        rpm: std::array::from_fn(|n| Some(word(2 + 2 * n)).filter(|&rpm| rpm < RPM_WRONG)),
        duty,
        liquid: (liquid > 0.0 && liquid <= 100.0).then_some(liquid),
        // 125 stands for "none".
        probes: [16, 18].map(|at| (1..=120).contains(&word(at)).then_some(r[at])),
    })
}

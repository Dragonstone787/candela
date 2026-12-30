//! ASUS Power Detector+ on ROG Astral graphics cards: the voltage and current of
//! each of the six 12 V pins of the card's 12V-2x6 power connector, the card's
//! total power as ASUS counts it, and the four board temperatures of GPU Tweak
//! III's thermal map, from an ITE IT8915 microcontroller on the card's I²C port
//! (port 1, where the ENE lighting controller sits too).
//!
//! **Read only.** Nothing is ever written to the chip: every transaction is an
//! I²C read of a register (its address, a repeated start, then the data) at 0x2B,
//! the only address its bus allows. Cards are recognised by ASUS's PCI subsystem
//! ids ([`CARDS`]); no other card's port is opened and no address is scanned.
//! Before its readings are trusted, the chip must identify itself the way GPU
//! Tweak III checks it ([`identify`]).
//!
//! Open projects that read the chip too, for comparison: ksokolowski/astral-hwmon (its MIT-licensed documentation and tools),
//! tgbender/astral-power-monitor and Timic3/astral-power-monitoring (Unlicense),
//! humza-khalid/12vhpwr-guard and senorcris/gpu-power-monitor (MIT). Facts only;
//! no code was copied.
//!
//! - 0x1E/0x1F: the firmware version, `0x1F << 8 | 0x1E`. From 0x510 the chip
//!   states its features in 0xFD (bit 1: pin currents, bit 2: thermal map);
//!   0x500 to 0x50F has both, and must read 0x15 0x89 ("8915") at 0x20/0x21.
//! - 0x80, 24 bytes: six (voltage, current) pairs, big-endian u16s in mV and mA,
//!   pin 6 first: pin `p`'s pair starts at byte `(6 - p) * 4`. GPU Tweak III's
//!   input voltage is pin 6's.
//! - 0x98, 4 bytes: one more (mV, mA) pair; GPU Tweak III's total power is twice
//!   its product.
//! - 0x60, 16 bytes: eight big-endian u16 temperatures in 0.1 °C, w0 to w7. The
//!   thermal map: left = mean of w0 and w7, top = w1 and w3, right = w2 and w5,
//!   bottom = w4; w6 isn't used. Its centre is the GPU temperature the driver
//!   reports, not one of these. Each word is named by its side
//!   ([`BOARD_WORDS`]: Left VRM, Top, Right VRM, Top, Bottom, Right VRM, not on
//!   the map, Left VRM); which of the board's eight sensor chips each is
//!   ([`ASTRAL_5090_BOARD`]) is **not known** ([`BOARD_NAMES_CONFIRMED`];
//!   docs/protocols/asus-astral-sensors.md §2).
//! - Windows reads at 100 kHz through NVAPI, port 1, one-byte registers, as GPU
//!   Tweak III does. On Linux only SMBus-style I²C block reads
//!   (`I2C_SMBUS_I2C_BLOCK_DATA`) work on the NVIDIA driver's adapter; a plain
//!   combined read returns zeros.

use crate::bus::{Op, SharedBus};
use crate::pci::{PciAddress, PciIds};
use candela_core::{DeviceError, DeviceResult};

/// The chip's 7-bit address.
pub const ADDRESS: u8 = 0x2B;
/// The firmware version: low byte here, high byte at the next register.
pub const VERSION_REGISTER: u8 = 0x1E;
/// The chip id older firmware must read here and at the next register.
pub const CHIP_ID_REGISTER: u8 = 0x20;
pub const CHIP_ID: [u8; 2] = [0x15, 0x89];
/// The features of firmware 0x510 and newer (0xFC is read with it).
pub const FEATURES_REGISTER: u8 = 0xFD;
/// The six pins' (mV, mA) pairs.
pub const PINS_REGISTER: u8 = 0x80;
pub const PINS_LEN: usize = 24;
/// The (mV, mA) pair GPU Tweak III's total power is twice of.
pub const TOTAL_REGISTER: u8 = 0x98;
pub const TOTAL_LEN: usize = 4;
/// The eight board temperatures of the thermal map.
pub const TEMPS_REGISTER: u8 = 0x60;
pub const TEMPS_LEN: usize = 16;
pub const PINS: usize = 6;
pub const BOARD_TEMPS: usize = 8;

/// ASUS's levels for one pin's current, as GPU Tweak III has them (see
/// [`PinLevel`]): below this a pin carries nothing, a bad contact.
pub const PIN_LOW_A: f64 = 0.01;
/// From here GPU Tweak III warns: it shows the pin in red.
pub const PIN_WARN_A: f64 = 9.2;
/// From here GPU Tweak III raises an alert.
pub const PIN_ALERT_A: f64 = 12.5;
/// From here GPU Tweak III shuts the PC down after a 10 second countdown (Candela
/// doesn't; shutting down is for the alerts to decide).
pub const PIN_CRITICAL_A: f64 = 17.0;
/// The current a 12V-2x6 pin is rated for (the PCI-SIG/Molex figure WireView
/// and others warn at).
pub const PIN_RATING_A: f64 = 9.5;

/// No pin of a powered card reads above this: more is a bad read.
const MAX_PIN_V: f64 = 13.0;
/// Some pin must read at least this: a frame without a 12 V rail is a bad read.
const MIN_RAIL_V: f64 = 6.0;
/// GPU Tweak III's glitch line: no pin carries this much, so a frame with more
/// is a bad read. Real dangerous currents (10 to 20 A) are well below it.
const GLITCH_A: f64 = 50.0;

pub const NVIDIA: u16 = 0x10DE;
pub const ASUS: u16 = 0x1043;

/// A card with Power Detector+.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Card {
    /// ASUS's PCI subsystem device id of the model.
    pub subsystem: u16,
    pub name: &'static str,
    /// An owner has reported Power Detector+ readings from a card with this id
    /// (astral-hwmon's and 12vhpwr-guard's reports). The others are ASUS's ids
    /// for the same family, read the same way.
    pub confirmed: bool,
}

const fn card(subsystem: u16, name: &'static str, confirmed: bool) -> Card {
    Card {
        subsystem,
        name,
        confirmed,
    }
}

/// The cards, by ASUS's subsystem id (vendor 0x1043) on an NVIDIA GPU: the open
/// projects' list (astral-hwmon's allow-list; tgbender/astral-power-monitor
/// matches nine of them). GPU Tweak III itself probes every card; Candela opens
/// only these ports. ASUS's BTF cards take their power through the motherboard
/// and are read another way, so they aren't here.
pub const CARDS: &[Card] = &[
    card(0x89E3, "ROG Astral RTX 5090 OC", true),
    card(0x89E4, "ROG Astral RTX 5090", false),
    card(0x89E5, "ROG Astral RTX 5090", false),
    card(0x8A2E, "ROG Astral RTX 5090 OC White", true),
    card(0x89EA, "ROG Astral RTX 5090 D OC", false),
    card(0x89EC, "ROG Astral LC RTX 5090 OC", true),
    card(0x89ED, "ROG Astral LC RTX 5090", true),
    card(0x8A61, "ROG Matrix RTX 5090", false),
    card(0x89DE, "ROG Astral RTX 5080 OC", false),
    card(0x89DF, "ROG Astral RTX 5080", true),
    card(0x8A2B, "ROG Astral RTX 5080 OC White", true),
    card(0x8A2C, "ROG Astral RTX 5080 White", false),
    card(0x8A45, "ROG Astral RTX 5080 OC Hatsune Miku", true),
];

/// The card with these ids, if it has Power Detector+.
pub fn find_card(ids: &PciIds) -> Option<&'static Card> {
    if ids.vendor != NVIDIA || ids.subsystem_vendor != ASUS {
        return None;
    }
    CARDS.iter().find(|c| c.subsystem == ids.subsystem_device)
}

/// What GPU Tweak III reads to identify the chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdRegisters {
    /// `0x1F << 8 | 0x1E`.
    pub version: u16,
    /// 0x20 and 0x21, read for firmware older than 0x510.
    pub chip_id: Option<[u8; 2]>,
    /// 0xFD, read for firmware 0x510 and newer.
    pub features: Option<u8>,
}

/// What the chip says about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chip {
    pub version: u16,
    /// Bit 1: pin currents; bit 2: thermal map.
    pub features: u8,
}

impl Chip {
    /// Whether it measures the pins.
    pub fn pins(self) -> bool {
        self.features & 0b10 != 0
    }

    /// Whether it has the thermal map's temperatures.
    pub fn thermal_map(self) -> bool {
        self.features & 0b100 != 0
    }
}

/// Whether the registers identify a Power Detector+ chip, as GPU Tweak III
/// decides: from firmware 0x510 the chip states its features; 0x500 to 0x50F has
/// them all if it reads "8915"; anything else isn't one. `Err` says why not.
pub fn identify(r: &IdRegisters) -> Result<Chip, String> {
    let v = r.version;
    if v == 0 || v == 0xFFFF {
        return Err(format!("it reads no firmware version ({v:#06x})"));
    }
    if v >= 0x510 {
        let features = r.features.ok_or("its feature register wasn't read")?;
        return Ok(Chip {
            version: v,
            features: features & 0x0F,
        });
    }
    match r.chip_id {
        Some(id) if id != CHIP_ID => Err(format!(
            "it isn't an IT8915 (firmware {v:#06x}, chip id {:02X} {:02X})",
            id[0], id[1]
        )),
        None => Err(format!("its chip id wasn't read (firmware {v:#06x})")),
        Some(_) if v >= 0x500 => Ok(Chip {
            version: v,
            features: 0x0F,
        }),
        Some(_) => Err(format!(
            "its firmware {v:#06x} is older than ASUS's software reads"
        )),
    }
}

/// ASUS's level for a pin's current, as GPU Tweak III colours and acts on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PinLevel {
    Normal,
    /// From 9.2 A, or a pin that carries nothing (a bad contact).
    Warning,
    /// From 12.5 A.
    Alert,
    /// From 17 A.
    Critical,
}

impl PinLevel {
    pub fn of(amps: f64) -> Self {
        if amps >= PIN_CRITICAL_A {
            Self::Critical
        } else if amps >= PIN_ALERT_A {
            Self::Alert
        } else if !(PIN_LOW_A..PIN_WARN_A).contains(&amps) {
            // No current (a bad contact), or past ASUS's warning line.
            Self::Warning
        } else {
            Self::Normal
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Warning => "warning",
            Self::Alert => "alert",
            Self::Critical => "critical",
        }
    }
}

/// One pin of the 12V-2x6 connector.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pin {
    pub volts: f64,
    pub amps: f64,
}

impl Pin {
    pub fn watts(self) -> f64 {
        self.volts * self.amps
    }
}

fn be16(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

fn short(bytes: &[u8], want: usize) -> Result<(), String> {
    if bytes.len() < want {
        return Err(format!(
            "the chip sent {} bytes, {want} expected",
            bytes.len()
        ));
    }
    Ok(())
}

/// Decodes register 0x80: pin 1 first. `Err` for a short frame, or one no
/// powered card sends: no 12 V rail at all, a pin above 13 V or above 50 A. A
/// single pin at 0 V and 0 A passes: that's a bad contact to show, not a bad read.
pub fn parse_pins(bytes: &[u8]) -> Result<[Pin; PINS], String> {
    short(bytes, PINS_LEN)?;
    let mut pins = [Pin::default(); PINS];
    for (i, pin) in pins.iter_mut().enumerate() {
        // Pin 1 (i = 0) is the last pair.
        let at = (PINS - 1 - i) * 4;
        *pin = Pin {
            volts: f64::from(be16(bytes, at)) / 1000.0,
            amps: f64::from(be16(bytes, at + 2)) / 1000.0,
        };
    }
    if pins.iter().all(|p| p.volts < MIN_RAIL_V) {
        return Err("no pin reads a 12 V rail: a bad read, dropped".into());
    }
    if let Some((i, p)) = pins.iter().enumerate().find(|(_, p)| p.volts > MAX_PIN_V) {
        return Err(format!(
            "pin {} reads {:.2} V, more than a 12 V rail: a bad read, dropped",
            i + 1,
            p.volts
        ));
    }
    if let Some((i, p)) = pins.iter().enumerate().find(|(_, p)| p.amps > GLITCH_A) {
        return Err(format!(
            "pin {} reads {:.1} A, more than a pin can carry: a bad read, dropped",
            i + 1,
            p.amps
        ));
    }
    Ok(pins)
}

/// GPU Tweak III's input voltage: pin 6's, the first word of register 0x80.
pub fn input_volts(pins: &[Pin; PINS]) -> f64 {
    pins[PINS - 1].volts
}

/// Decodes register 0x98 into GPU Tweak III's total power in W: twice the
/// product of its (mV, mA) pair.
pub fn parse_total(bytes: &[u8]) -> Result<f64, String> {
    short(bytes, TOTAL_LEN)?;
    let volts = f64::from(be16(bytes, 0)) / 1000.0;
    let amps = f64::from(be16(bytes, 2)) / 1000.0;
    if !(MIN_RAIL_V..=MAX_PIN_V).contains(&volts) || amps > PINS as f64 * GLITCH_A {
        return Err(format!(
            "the total reads {volts:.2} V and {amps:.1} A: a bad read, dropped"
        ));
    }
    Ok(2.0 * volts * amps)
}

/// The part of the board a word measures, as far as the evidence says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardPart {
    /// At a column of the GPU's voltage regulator: both sensors it may be sit
    /// at one.
    Vrm,
    /// Somewhere on the board; the evidence says no more.
    Board,
}

impl BoardPart {
    pub fn as_str(self) -> &'static str {
        match self {
            BoardPart::Vrm => "vrm",
            BoardPart::Board => "board",
        }
    }
}

/// One word of register 0x60: its name, the part it measures, and the side of
/// GPU Tweak III's thermal map it counts towards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardWord {
    /// The key in the API (`w0`). Sensor ids use the word number
    /// (`board_w0`), so they survive a renaming.
    pub id: &'static str,
    pub name: &'static str,
    pub part: BoardPart,
    /// `top`, `left`, `right` or `bottom`; `None` for w6, which GPU Tweak III
    /// doesn't show.
    pub side: Option<&'static str>,
}

const fn word(id: &'static str, name: &'static str, part: BoardPart, side: Option<&'static str>) -> BoardWord {
    BoardWord { id, name, part, side }
}

/// The eight words, w0 first, named only as far as the evidence goes
/// (docs/protocols/asus-astral-sensors.md §2): by the side of GPU Tweak III's
/// thermal map each counts to (see [`thermal_map`]), and the left and right
/// pairs by the two sensors at that side of the Astral RTX 5090's board, which
/// sit at the core VRM columns ([`ASTRAL_5090_BOARD`]). Which word is which
/// sensor isn't known. HWMonitor's names ("Core", "Memory #1"…) aren't used:
/// the board has no sensor at the die, and its right column is core VRM.
pub const BOARD_WORDS: [BoardWord; BOARD_TEMPS] = [
    word("w0", "Left VRM", BoardPart::Vrm, Some("left")),
    word("w1", "Top", BoardPart::Board, Some("top")),
    word("w2", "Right VRM", BoardPart::Vrm, Some("right")),
    word("w3", "Top", BoardPart::Board, Some("top")),
    word("w4", "Bottom", BoardPart::Board, Some("bottom")),
    word("w5", "Right VRM", BoardPart::Vrm, Some("right")),
    word("w6", "Not on GPU Tweak III's map", BoardPart::Board, None),
    word("w7", "Left VRM", BoardPart::Vrm, Some("left")),
];

/// Whether it's known which sensor on the board each word is (an owner warming
/// one spot at a time on several cards, or ASUS's word). Until then the website
/// says the places are assumed, and an owner can place the words on their own
/// card (the config's `gpu_board_sensors`).
pub const BOARD_NAMES_CONFIRMED: bool = false;

/// One of the small temperature sensor chips on a board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardSpot {
    /// Its reference designator, printed on the board ("SU317").
    pub name: &'static str,
    /// Where it is, in thousandths of the board (±20): x from the display
    /// bracket (0) to the far end (1000), y from the top edge (0) to the PCI
    /// Express edge (1000).
    pub x: u16,
    pub y: u16,
    /// Where it is, in words.
    pub place: &'static str,
    /// The two words that may be this sensor: the GPU Tweak III side group its
    /// place belongs to. An inference, not a fact (see [`ASTRAL_5090_BOARD`]).
    pub words: [usize; 2],
    /// The one of them shown here until the owner places the words. Every word is
    /// shown once. Which of the pair it is, is a guess (see [`ASTRAL_5090_BOARD`]).
    pub word: usize,
}

/// Where a board's sensor chips are, for the cards built on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardLayout {
    /// The website's key for the board's drawing.
    pub id: &'static str,
    pub name: &'static str,
    /// ASUS's PCI subsystem device ids of the cards on this board.
    pub subsystems: &'static [u16],
    pub spots: &'static [BoardSpot],
}

const fn spot(name: &'static str, x: u16, y: u16, place: &'static str, words: [usize; 2], word: usize) -> BoardSpot {
    BoardSpot { name, x, y, place, words, word }
}

/// The ROG Astral RTX 5090's board (CG14530BS), from TechPowerUp's photos of
/// the ROG-ASTRAL-RTX5090-O32G-GAMING: eight identical small chips, SU310 to
/// SU317, taken to be the thermal map's eight sensors (eight, like the words;
/// no source says so). None is at or near the die. Each spot's two words are
/// the GPU Tweak III side its place belongs to: left (w0, w7) at the left VRM
/// column, right (w2, w5) at the right VRM column, top (w1, w3) along the top
/// edge, bottom (w4) and the unshown w6 along the PCI Express edge. Only the OC
/// card was photographed; the non-OC and White cards are taken to be the same
/// board.
///
/// Within a pair the order is a guess, so that each chip can show one number. One pair
/// has a reason: w6 was the coolest word on an idle card, and SU311 is the only chip at
/// the board's edge, away from everything that gets warm.
pub const ASTRAL_5090_BOARD: BoardLayout = BoardLayout {
    id: "astral-5090",
    name: "ROG Astral RTX 5090 (board CG14530BS)",
    subsystems: &[0x89E3, 0x89E4, 0x89E5, 0x8A2E],
    spots: &[
        spot("SU317", 110, 160, "top of the left VRM column, by the bracket", [0, 7], 7),
        spot("SU310", 90, 910, "bottom of the left VRM column", [0, 7], 0),
        spot("SU316", 330, 170, "above the top-left memory chips, by a memory phase", [1, 3], 3),
        spot("SU315", 930, 160, "beside the 12V-2x6 connector", [1, 3], 1),
        spot("SU314", 700, 120, "top of the right VRM column", [2, 5], 5),
        spot("SU313", 710, 940, "bottom of the right VRM column", [2, 5], 2),
        spot("SU311", 230, 980, "bottom edge, above the left of the PCI Express fingers", [4, 6], 6),
        spot("SU312", 490, 860, "below the bottom-right memory chip", [4, 6], 4),
    ],
};

/// The board of the card with this ASUS subsystem device id, where Candela
/// knows where its sensors are.
pub fn board_layout(subsystem: u16) -> Option<&'static BoardLayout> {
    [&ASTRAL_5090_BOARD].into_iter().find(|b| b.subsystems.contains(&subsystem))
}

/// The word shown at each of the board's spots, in their order, with the owner's placing
/// applied (`w0` → `SU317`; what doesn't fit the board is left out): a placed word is at
/// its spot, and the word that was there goes to where the placed one was, so that every
/// word stays shown once.
pub fn shown_words<'a>(board: &BoardLayout, placed: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<usize> {
    let mut shown: Vec<usize> = board.spots.iter().map(|s| s.word).collect();
    for (w, s) in placed {
        let word = BOARD_WORDS.iter().position(|b| b.id == w);
        let was = word.and_then(|w| shown.iter().position(|&x| x == w));
        let is = board.spots.iter().position(|x| x.name == s);
        if let (Some(was), Some(is)) = (was, is) {
            shown.swap(was, is);
        }
    }
    shown
}

/// Checks an owner's placing of words on spots (`w0` → `SU317`): known words
/// and spots of this board, each spot at most once.
pub fn check_placing<'a>(
    board: &BoardLayout,
    placed: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Result<(), String> {
    let mut used: Vec<&str> = Vec::new();
    for (w, s) in placed {
        if !BOARD_WORDS.iter().any(|b| b.id == w) {
            return Err(format!("unknown word {w:?} (expected w0 to w7)"));
        }
        if !board.spots.iter().any(|x| x.name == s) {
            return Err(format!("{s:?} isn't a sensor on the {}", board.name));
        }
        if used.contains(&s) {
            return Err(format!("{s} is given to two words"));
        }
        used.push(s);
    }
    Ok(())
}

/// Register 0x60 as the chip sends it: eight big-endian u16s, w0 first.
pub fn parse_board_words(bytes: &[u8]) -> Result<[u16; BOARD_TEMPS], String> {
    short(bytes, TEMPS_LEN)?;
    let mut w = [0; BOARD_TEMPS];
    for (i, v) in w.iter_mut().enumerate() {
        *v = be16(bytes, i * 2);
    }
    Ok(w)
}

/// The words as text for a log or the probe: `w0=0x0195 (40.5 °C) …`.
pub fn words_text(w: &[u16; BOARD_TEMPS]) -> String {
    w.iter().enumerate().map(|(i, v)| format!("w{i}={v:#06x} ({:.1} °C)", f64::from(*v) / 10.0)).collect::<Vec<_>>().join(" ")
}

/// Decodes register 0x60, in °C, w0 first. A word reading 0 or above 150 °C
/// (nothing fitted, or a bad read: GPU Tweak III drops a word whose top bit is
/// set) is `None`.
pub fn parse_board_temps(bytes: &[u8]) -> Result<[Option<f64>; BOARD_TEMPS], String> {
    Ok(board_temps(&parse_board_words(bytes)?))
}

/// The words in °C; a word of 0 or above 150 °C is `None`.
pub fn board_temps(w: &[u16; BOARD_TEMPS]) -> [Option<f64>; BOARD_TEMPS] {
    w.map(|v| {
        let c = f64::from(v) / 10.0;
        (c > 0.0 && c <= 150.0).then_some(c)
    })
}

/// GPU Tweak III's thermal map, in °C, around the GPU in its centre.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ThermalMap {
    pub top: Option<f64>,
    pub left: Option<f64>,
    pub right: Option<f64>,
    pub bottom: Option<f64>,
}

/// The thermal map from register 0x60's words: left = w0 and w7, top = w1 and
/// w3, right = w2 and w5 (the mean of the two, or the one that reads), bottom =
/// w4. w6 isn't used.
pub fn thermal_map(w: &[Option<f64>; BOARD_TEMPS]) -> ThermalMap {
    let mean = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) => Some((a + b) / 2.0),
        (x, None) | (None, x) => x,
    };
    ThermalMap {
        top: mean(w[1], w[3]),
        left: mean(w[0], w[7]),
        right: mean(w[2], w[5]),
        bottom: w[4],
    }
}

/// What the website and the sensor source show for the connector.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    pub watts: f64,
    pub amps: f64,
    /// The busiest pin's current.
    pub max_amps: f64,
    /// The busiest pin, 1 to 6.
    pub max_pin: usize,
    /// How far the busiest pin is above the average pin, in percent of the average.
    pub imbalance_pct: f64,
}

/// Sums and the busiest pin.
pub fn totals(pins: &[Pin; PINS]) -> Totals {
    let amps: f64 = pins.iter().map(|p| p.amps).sum();
    let (max_i, max) = pins.iter().enumerate().fold((0, 0.0_f64), |best, (i, p)| {
        if p.amps > best.1 { (i, p.amps) } else { best }
    });
    let avg = amps / PINS as f64;
    Totals {
        watts: pins.iter().map(|p| p.watts()).sum(),
        amps,
        max_amps: max,
        max_pin: max_i + 1,
        imbalance_pct: if avg > 0.1 {
            (max / avg - 1.0) * 100.0
        } else {
            0.0
        },
    }
}

/// Below this a pin carries nothing (ASUS says so below [`PIN_LOW_A`]; a little
/// more leaves room for what the chip measures on an open pin).
pub const PIN_IDLE_A: f64 = 0.1;
/// The other pins must carry this much on average before an idle one says something:
/// the cable's six 12V wires share the load, so a sound pin then carries its part.
const PIN_BUSY_A: f64 = 2.0;

/// The pins (1 to 6) without current while the others carry much: a pin or wire
/// without contact. None while the card draws little.
pub fn idle_pins(pins: &[Pin; PINS]) -> Vec<usize> {
    idle_of(&std::array::from_fn(|i| pins[i].amps))
}

/// The same from the pins' currents alone, A.
pub fn idle_of(amps: &[f64; PINS]) -> Vec<usize> {
    let (idle, busy): (Vec<usize>, Vec<usize>) = (0..PINS).partition(|i| amps[*i] < PIN_IDLE_A);
    let amps: f64 = busy.iter().map(|i| amps[*i]).sum();
    if busy.is_empty() || amps / (busy.len() as f64) < PIN_BUSY_A {
        return Vec::new();
    }
    idle.into_iter().map(|i| i + 1).collect()
}

/// One card's Power Detector+, ready to read.
pub struct PowerDetector {
    bus: SharedBus,
    pub card: &'static Card,
    /// Stable across restarts: the card's PCI address (`pci-1-0-0`), else its
    /// place on the bus.
    pub key: String,
    /// The card's PCI address, where known.
    pub address: Option<PciAddress>,
    /// Where the chip is, for notes.
    pub location: String,
    /// What the chip said about itself, once [`PowerDetector::identify`] ran.
    pub chip: Option<Chip>,
}

impl PowerDetector {
    /// `bus` must allow only [`ADDRESS`].
    pub fn new(
        bus: SharedBus,
        card: &'static Card,
        address: Option<PciAddress>,
        fallback_key: &str,
    ) -> Self {
        let key = address.map_or_else(|| fallback_key.to_string(), pci_key);
        Self {
            location: bus.label().to_string(),
            bus,
            card,
            key,
            address,
            chip: None,
        }
    }

    /// Reads `len` bytes from `register`, the only kind of transaction there is
    /// (`candela probe astral` shows them raw).
    pub fn read_raw(&self, register: u8, len: usize) -> DeviceResult<Vec<u8>> {
        let bytes = self
            .bus
            .execute(Op::ReadI2cBlock {
                addr: ADDRESS,
                cmd: register,
                len,
            })?
            .into_block()?;
        if bytes.len() < len {
            return Err(DeviceError::Protocol(format!(
                "register {register:#04x}: the chip sent {} bytes, {len} expected",
                bytes.len()
            )));
        }
        Ok(bytes)
    }

    fn byte(&self, register: u8) -> DeviceResult<u8> {
        Ok(self.read_raw(register, 1)?[0])
    }

    /// The registers GPU Tweak III identifies the chip by, one byte at a time as
    /// it reads them: the version, then the features (0xFC and 0xFD) or, on older
    /// firmware, the chip id.
    pub fn read_id_registers(&self) -> DeviceResult<IdRegisters> {
        let version = u16::from_le_bytes([
            self.byte(VERSION_REGISTER)?,
            self.byte(VERSION_REGISTER + 1)?,
        ]);
        if version >= 0x510 {
            self.byte(FEATURES_REGISTER - 1)?;
            Ok(IdRegisters {
                version,
                chip_id: None,
                features: Some(self.byte(FEATURES_REGISTER)?),
            })
        } else {
            Ok(IdRegisters {
                version,
                chip_id: Some([
                    self.byte(CHIP_ID_REGISTER)?,
                    self.byte(CHIP_ID_REGISTER + 1)?,
                ]),
                features: None,
            })
        }
    }

    /// Asks the chip what it is and keeps the answer; `Err` when it isn't a
    /// Power Detector+ chip.
    pub fn identify(&mut self) -> DeviceResult<Chip> {
        let chip = identify(&self.read_id_registers()?).map_err(DeviceError::Protocol)?;
        self.chip = Some(chip);
        Ok(chip)
    }

    /// The six pins, pin 1 first.
    pub fn read_pins(&self) -> DeviceResult<[Pin; PINS]> {
        parse_pins(&self.read_raw(PINS_REGISTER, PINS_LEN)?).map_err(DeviceError::Protocol)
    }

    /// GPU Tweak III's total power, in W.
    pub fn read_total(&self) -> DeviceResult<f64> {
        parse_total(&self.read_raw(TOTAL_REGISTER, TOTAL_LEN)?).map_err(DeviceError::Protocol)
    }

    /// The eight words of register 0x60 as the chip sends them, w0 first.
    pub fn read_board_words(&self) -> DeviceResult<[u16; BOARD_TEMPS]> {
        parse_board_words(&self.read_raw(TEMPS_REGISTER, TEMPS_LEN)?).map_err(DeviceError::Protocol)
    }

    /// The eight words of register 0x60 in °C, w0 first.
    pub fn read_board_temps(&self) -> DeviceResult<[Option<f64>; BOARD_TEMPS]> {
        Ok(board_temps(&self.read_board_words()?))
    }

    /// The thermal map's four temperatures.
    pub fn read_thermal_map(&self) -> DeviceResult<ThermalMap> {
        Ok(thermal_map(&self.read_board_temps()?))
    }
}

/// The key of a card by PCI address, like Windows' GPU counters name it:
/// `pci-<bus>-<device>-<function>`, in decimal.
pub fn pci_key(a: PciAddress) -> String {
    format!("pci-{}-{}-{}", a.bus, a.device, a.function)
}

/// What [`detect`] found.
#[derive(Default)]
pub struct Found {
    pub detectors: Vec<PowerDetector>,
    /// Why a recognised card can't be read (no permission to open its port, a
    /// chip that doesn't identify). PCs without a recognised card get no note.
    pub notes: Vec<String>,
}

/// Opens the Power Detector+ of every recognised card whose chip identifies
/// itself. Reads PCI ids (NVAPI on Windows, sysfs on Linux), opens only the ports
/// of cards in [`CARDS`] and reads the chip's identification registers.
pub fn detect() -> Found {
    let mut found = open_all();
    for mut det in std::mem::take(&mut found.detectors) {
        match det.identify() {
            Ok(chip) if chip.pins() => found.detectors.push(det),
            Ok(chip) => found.notes.push(format!(
                "{}: its Power Detector+ chip (firmware {:#06x}, features {:#x}) doesn't measure the pins",
                det.card.name, chip.version, chip.features
            )),
            Err(e) => found.notes.push(format!(
                "{}: the chip at 0x2B on {} isn't read: {e}",
                det.card.name, det.location
            )),
        }
    }
    found
}

/// Opens the port of every recognised card without sending anything to the chip
/// (`candela probe astral` reads it raw).
pub fn open_all() -> Found {
    let mut found = Found::default();
    platform::detect(&mut found);
    found
}

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::nvapi;
    use crate::ports::{Locked, NVIDIA_MUTEX, nvapi_port_key, shared_mutex};

    pub(super) fn detect(found: &mut Found) {
        // Without NVAPI there is no NVIDIA card, so nothing to say.
        let api = match nvapi::win::Api::shared() {
            Ok(api) => api,
            Err(e) => {
                tracing::debug!("ASUS Power Detector+: {e}");
                return;
            }
        };
        if !api.has_i2c() {
            tracing::debug!("ASUS Power Detector+: {}", nvapi::NO_I2C_NOTE);
            return;
        }
        let gpus = match api.gpus() {
            Ok(g) => g,
            Err(e) => {
                tracing::debug!("ASUS Power Detector+: {e}");
                return;
            }
        };
        for gpu in gpus {
            let Some(card) = gpu.ids.as_ref().and_then(find_card) else {
                continue;
            };
            let location = format!(
                "NVAPI GPU {} (PCI {}), I2C port {}",
                gpu.index,
                gpu.address
                    .map_or_else(|| "address unknown".to_string(), |a| a.to_string()),
                nvapi::RGB_PORT
            );
            let bus = crate::card_bus::port(&api, &gpu, location, nvapi::I2C_SPEED_100KHZ);
            let key = nvapi_port_key(gpu.address, gpu.index, nvapi::RGB_PORT);
            let locked = Locked::new(bus, &key).sharing(shared_mutex(NVIDIA_MUTEX));
            match SharedBus::spawn(Box::new(locked), &[ADDRESS]) {
                Ok(bus) => found.detectors.push(PowerDetector::new(
                    bus,
                    card,
                    gpu.address,
                    &format!("nvapi-{}", gpu.index),
                )),
                Err(e) => found.notes.push(format!("{}: {e}", card.name)),
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use crate::ports::{Locked, i2c_dev_key};

    pub(super) fn detect(found: &mut Found) {
        for port in crate::linux::nvidia_rgb_ports() {
            let Some(card) = find_card(&port.ids) else {
                continue;
            };
            let bus = match crate::linux::open_port(&port) {
                Ok(bus) => bus,
                Err(note) => {
                    found.notes.push(format!("{}: {note}", card.name));
                    continue;
                }
            };
            let locked = Locked::new(bus, &i2c_dev_key(port.number));
            match SharedBus::spawn(Box::new(locked), &[ADDRESS]) {
                Ok(bus) => found.detectors.push(PowerDetector::new(
                    bus,
                    card,
                    port.address,
                    &format!("i2c-{}", port.number),
                )),
                Err(e) => found.notes.push(format!("{}: {e}", card.name)),
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use super::*;

    pub(super) fn detect(_found: &mut Found) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Reply;
    use crate::mock::MockBus;
    use std::collections::HashMap;

    const ASTRAL: PciIds = PciIds {
        vendor: NVIDIA,
        device: 0x2B85,
        subsystem_vendor: ASUS,
        subsystem_device: 0x89E3,
    };

    /// A frame as the chip sends it: pin 6 first, each (mV, mA) big-endian.
    fn frame(pins: [(u16, u16); PINS]) -> Vec<u8> {
        pins.iter()
            .rev()
            .flat_map(|(mv, ma)| mv.to_be_bytes().into_iter().chain(ma.to_be_bytes()))
            .collect()
    }

    /// The loaded frame astral-hwmon published from another owner's card (issue
    /// #2): 7.92 to 8.34 A at 11.90 to 11.92 V, about 586 W.
    const LOADED: [(u16, u16); PINS] = [
        (11_900, 7_920),
        (11_910, 8_120),
        (11_920, 8_220),
        (11_910, 8_340),
        (11_900, 8_320),
        (11_920, 8_300),
    ];

    /// astral-hwmon's idle sample of register 0x60, in 0.1 °C.
    const IDLE_TEMPS: [u16; 8] = [453, 476, 473, 467, 488, 481, 423, 453];

    #[test]
    fn recognises_only_the_open_projects_ids() {
        assert_eq!(find_card(&ASTRAL).unwrap().name, "ROG Astral RTX 5090 OC");
        let lc = PciIds {
            subsystem_device: 0x89EC,
            ..ASTRAL
        };
        assert!(find_card(&lc).unwrap().confirmed);
        // The dev server's RTX 3090s (Gigabyte, 1458:4043): never touched.
        let gigabyte = PciIds {
            vendor: NVIDIA,
            device: 0x2204,
            subsystem_vendor: 0x1458,
            subsystem_device: 0x4043,
        };
        assert!(find_card(&gigabyte).is_none());
        // The same subsystem id from another vendor, or on an AMD GPU: no.
        for other in [
            PciIds {
                subsystem_vendor: 0x1462,
                ..ASTRAL
            },
            PciIds {
                vendor: 0x1002,
                ..ASTRAL
            },
            // An ASUS card without Power Detector+ (a TUF), and a BTF card,
            // which takes its power through the motherboard.
            PciIds {
                subsystem_device: 0x89EE,
                ..ASTRAL
            },
            PciIds {
                subsystem_device: 0x8A3C,
                ..ASTRAL
            },
        ] {
            assert!(find_card(&other).is_none(), "{other:?}");
        }
        let mut ids: Vec<u16> = CARDS.iter().map(|c| c.subsystem).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), CARDS.len(), "an id is listed twice");
        assert_eq!(CARDS.len(), 13);
    }

    #[test]
    fn identifies_the_chip_as_gpu_tweak_does() {
        let new = |version, features| IdRegisters {
            version,
            chip_id: None,
            features: Some(features),
        };
        let old = |version, chip_id| IdRegisters {
            version,
            chip_id: Some(chip_id),
            features: None,
        };
        let chip = identify(&new(0x0512, 0xF6)).unwrap();
        assert_eq!(
            chip,
            Chip {
                version: 0x0512,
                features: 0x06
            }
        );
        assert!(chip.pins() && chip.thermal_map());
        let pins_only = identify(&new(0x0510, 0x02)).unwrap();
        assert!(pins_only.pins() && !pins_only.thermal_map());
        assert!(!identify(&new(0x0600, 0x04)).unwrap().pins());
        // 0x500 to 0x50F: everything, if it is an IT8915.
        assert_eq!(identify(&old(0x0505, CHIP_ID)).unwrap().features, 0x0F);
        assert!(
            identify(&old(0x0505, [0, 0]))
                .unwrap_err()
                .contains("isn't an IT8915")
        );
        assert!(
            identify(&old(0x0400, CHIP_ID))
                .unwrap_err()
                .contains("older")
        );
        // Nothing answering: all zeros or all ones.
        assert!(identify(&new(0xFFFF, 0xFF)).is_err());
        assert!(identify(&old(0, [0, 0])).is_err());
        assert!(
            identify(&IdRegisters {
                version: 0x0512,
                chip_id: None,
                features: None
            })
            .is_err()
        );
    }

    #[test]
    fn asus_levels_per_pin() {
        use PinLevel::*;
        let levels: Vec<PinLevel> = [
            0.0, 0.009, 0.01, 8.3, 9.19, 9.2, 12.49, 12.5, 16.9, 17.0, 25.0,
        ]
        .into_iter()
        .map(PinLevel::of)
        .collect();
        assert_eq!(
            levels,
            [
                Warning, Warning, Normal, Normal, Normal, Warning, Warning, Alert, Alert, Critical,
                Critical
            ]
        );
        assert_eq!(Critical.as_str(), "critical");
        assert!(Warning < Alert);
    }

    #[test]
    fn decodes_the_pins_in_reverse_order() {
        let pins = parse_pins(&frame(LOADED)).unwrap();
        assert_eq!(
            pins[0],
            Pin {
                volts: 11.9,
                amps: 7.92
            }
        );
        assert_eq!(
            pins[3],
            Pin {
                volts: 11.91,
                amps: 8.34
            }
        );
        assert_eq!(
            pins[5],
            Pin {
                volts: 11.92,
                amps: 8.3
            }
        );
        // GPU Tweak III's input voltage: the first word on the wire, pin 6's.
        assert_eq!(input_volts(&pins), 11.92);
        let t = totals(&pins);
        assert!((t.amps - 49.22).abs() < 1e-9);
        assert!((t.watts - 586.2).abs() < 0.5, "{}", t.watts);
        assert_eq!((t.max_pin, t.max_amps), (4, 8.34));
        assert!(
            (t.imbalance_pct - 1.666).abs() < 0.01,
            "{}",
            t.imbalance_pct
        );
        // Pin 1 is the last pair on the wire (bytes 0x94 to 0x97).
        let bytes = frame(LOADED);
        assert_eq!(&bytes[20..24], &[0x2E, 0x7C, 0x1E, 0xF0]);
    }

    /// A pin without current counts only while the others carry much.
    #[test]
    fn idle_pins_stand_out_only_under_load() {
        let none: [usize; 0] = [];
        let pins = |amps: [f64; PINS]| amps.map(|amps| Pin { volts: 12.0, amps });
        assert_eq!(idle_pins(&parse_pins(&frame(LOADED)).unwrap()), none);
        assert_eq!(idle_pins(&pins([8.0, 8.0, 0.0, 8.0, 8.0, 8.0])), [3]);
        assert_eq!(idle_pins(&pins([0.02, 12.0, 0.0, 12.0, 12.0, 12.0])), [1, 3]);
        // The desktop: a few watts, spread as the contacts will have it.
        assert_eq!(idle_pins(&pins([0.6, 0.4, 0.0, 0.5, 0.5, 0.4])), none);
        assert_eq!(idle_pins(&pins([0.0; PINS])), none);
        // Uneven, but it carries something: the busiest pin's alert is for that.
        assert_eq!(idle_pins(&pins([14.0, 9.0, 0.5, 9.0, 9.0, 9.0])), none);
    }

    #[test]
    fn drops_frames_no_card_sends() {
        assert!(parse_pins(&[0; 23]).is_err());
        // Linux's plain combined read returns zeros: no 12 V rail.
        assert!(parse_pins(&[0; 24]).unwrap_err().contains("12 V rail"));
        // A floating bus reads 0xFF: 65.5 V.
        assert!(
            parse_pins(&[0xFF; 24])
                .unwrap_err()
                .contains("more than a 12 V rail")
        );
        let mut hot = LOADED;
        hot[2].1 = 51_000;
        assert!(parse_pins(&frame(hot)).unwrap_err().contains("pin 3"));
        // Real danger currents pass, and so does a pin that carries nothing.
        hot[2].1 = 31_000;
        assert_eq!(parse_pins(&frame(hot)).unwrap()[2].amps, 31.0);
        let mut loose = LOADED;
        loose[4] = (0, 0);
        let pins = parse_pins(&frame(loose)).unwrap();
        assert_eq!(PinLevel::of(pins[4].amps), PinLevel::Warning);
    }

    #[test]
    fn total_power_as_gpu_tweak_counts_it() {
        // About half of the pins' 586 W at 11.9 V; ASUS doubles it.
        let bytes = [11_900u16.to_be_bytes(), 24_930u16.to_be_bytes()].concat();
        let w = parse_total(&bytes).unwrap();
        assert!((w - 593.3).abs() < 0.1, "{w}");
        assert!(parse_total(&bytes[..3]).is_err());
        assert!(parse_total(&[0; 4]).is_err());
        assert!(parse_total(&[0xFF; 4]).is_err());
    }

    #[test]
    fn the_thermal_map_from_the_eight_words() {
        let bytes: Vec<u8> = IDLE_TEMPS.iter().flat_map(|v| v.to_be_bytes()).collect();
        let w = parse_board_temps(&bytes).unwrap();
        assert_eq!(w[0], Some(45.3));
        assert_eq!(w[6], Some(42.3));
        let map = thermal_map(&w);
        let near = |a: Option<f64>, b: f64| (a.unwrap() - b).abs() < 1e-9;
        assert!(near(map.left, 45.3), "w0 and w7");
        assert!(near(map.top, 47.15), "w1 and w3");
        assert!(near(map.right, 47.7), "w2 and w5");
        assert!(near(map.bottom, 48.8), "w4");
        // A word that doesn't read leaves its partner; a word with the top bit set
        // (or 0) reads nothing.
        let mut raw = IDLE_TEMPS;
        raw[7] = 0;
        raw[4] = 0x8123;
        let bytes: Vec<u8> = raw.iter().flat_map(|v| v.to_be_bytes()).collect();
        let map = thermal_map(&parse_board_temps(&bytes).unwrap());
        assert!(near(map.left, 45.3));
        assert_eq!(map.bottom, None);
        assert!(parse_board_temps(&bytes[..15]).is_err());
        assert_eq!(parse_board_temps(&[0xFF; 16]).unwrap(), [None; 8]);
    }

    #[test]
    fn the_eight_words_by_name() {
        // The owner's HWMonitor values on an idle Astral RTX 5090, as the chip
        // would send them if the names are right.
        let hwmonitor: [u16; 8] = [405, 431, 423, 431, 441, 428, 363, 416];
        let bytes: Vec<u8> = hwmonitor.iter().flat_map(|v| v.to_be_bytes()).collect();
        let w = parse_board_words(&bytes).unwrap();
        assert_eq!(w, hwmonitor);
        let c = board_temps(&w);
        let named: Vec<(&str, f64)> = BOARD_WORDS.iter().zip(c).map(|(b, t)| (b.name, t.unwrap())).collect();
        assert_eq!(named[0], ("Left VRM", 40.5));
        assert_eq!(named[1], ("Top", 43.1));
        assert_eq!(named[4], ("Bottom", 44.1));
        assert_eq!(named[6], ("Not on GPU Tweak III's map", 36.3));
        // No word is named for the die or the memory: the board has no sensor at
        // the die, and its right column is core VRM.
        assert!(BOARD_WORDS.iter().all(|b| !["Core", "Memory"].iter().any(|n| b.name.contains(n))));
        assert!(BOARD_WORDS.iter().enumerate().all(|(i, b)| b.id == format!("w{i}")));
        assert!(words_text(&w).starts_with("w0=0x0195 (40.5 °C) w1=0x01af (43.1 °C)"));
        // Each named word sits on the side of GPU Tweak III's map it counts to.
        let map = thermal_map(&c);
        let side = |s: &str| -> Vec<f64> { BOARD_WORDS.iter().zip(c).filter(|(b, _)| b.side == Some(s)).map(|(_, t)| t.unwrap()).collect() };
        let mean = |v: Vec<f64>| v.iter().sum::<f64>() / v.len() as f64;
        assert!((map.left.unwrap() - mean(side("left"))).abs() < 1e-9);
        assert!((map.top.unwrap() - mean(side("top"))).abs() < 1e-9);
        assert!((map.right.unwrap() - mean(side("right"))).abs() < 1e-9);
        assert!((map.bottom.unwrap() - mean(side("bottom"))).abs() < 1e-9);
        assert_eq!(BOARD_WORDS.iter().filter(|b| b.side.is_none()).count(), 1, "w6 only");
        // In the idle words Candela's tests hold, w6 is the coolest and w4 the
        // warmest too.
        let idle = board_temps(&IDLE_TEMPS);
        let min = (0..8).min_by(|a, b| idle[*a].partial_cmp(&idle[*b]).unwrap()).unwrap();
        let max = (0..8).max_by(|a, b| idle[*a].partial_cmp(&idle[*b]).unwrap()).unwrap();
        assert_eq!((min, max), (6, 4));
    }

    #[test]
    fn the_astral_5090_board_and_its_spots() {
        let b = board_layout(0x89E3).unwrap();
        assert_eq!(b.id, "astral-5090");
        assert_eq!(b.spots.len(), BOARD_TEMPS);
        assert!(board_layout(0x89DF).is_none(), "the RTX 5080's board isn't drawn");
        // Each word may be one of exactly two spots, and those two spots share
        // their GPU Tweak III side (w6, on no side, shares the bottom's).
        for (i, w) in BOARD_WORDS.iter().enumerate() {
            let at: Vec<&BoardSpot> = b.spots.iter().filter(|s| s.words.contains(&i)).collect();
            assert_eq!(at.len(), 2, "w{i}");
            assert_eq!(at[0].words, at[1].words, "w{i}");
            let partner = at[0].words.iter().copied().find(|&x| x != i).unwrap();
            let sides = (w.side, BOARD_WORDS[partner].side);
            assert!(sides.0 == sides.1 || sides == (Some("bottom"), None) || sides == (None, Some("bottom")), "w{i}: {sides:?}");
        }
        // Each spot shows one word of its pair, and every word is shown once.
        assert!(b.spots.iter().all(|s| s.words.contains(&s.word)));
        let mut shown = shown_words(b, []);
        shown.sort_unstable();
        assert_eq!(shown, [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(b.spots.iter().find(|s| s.name == "SU311").unwrap().word, 6, "the coolest word, at the edge");
        // No spot at or near the die (its centre at 420, 520).
        assert!(b.spots.iter().all(|s| (i32::from(s.x) - 420).abs() > 150 || (i32::from(s.y) - 520).abs() > 150));
        // An owner's placing: known words and spots, each spot once.
        assert!(check_placing(b, [("w0", "SU317"), ("w7", "SU310")]).is_ok());
        assert!(check_placing(b, [("w0", "SU317"), ("w7", "SU317")]).unwrap_err().contains("two words"));
        assert!(check_placing(b, [("w8", "SU317")]).is_err());
        assert!(check_placing(b, [("w0", "SU300")]).is_err());
    }

    #[test]
    fn a_placed_word_is_shown_at_its_spot_and_every_word_once() {
        let b = &ASTRAL_5090_BOARD;
        let at = |shown: &[usize], name: &str| shown[b.spots.iter().position(|s| s.name == name).unwrap()];
        let s = shown_words(b, []);
        let expected = [("SU310", 0), ("SU317", 7), ("SU313", 2), ("SU314", 5), ("SU315", 1), ("SU316", 3), ("SU311", 6), ("SU312", 4)];
        for (name, word) in expected {
            assert_eq!(at(&s, name), word, "{name}");
        }
        // Its old partner takes the other spot of the pair; the others stay.
        let s = shown_words(b, [("w0", "SU317")]);
        assert_eq!((at(&s, "SU317"), at(&s, "SU310"), at(&s, "SU311")), (0, 7, 6));
        // Placed where it is shown already, and what the board doesn't have.
        assert_eq!(shown_words(b, [("w0", "SU310"), ("w9", "SU311"), ("w1", "SU999")]), shown_words(b, []));
        // Across the pairs, several at once: each placed word at its spot, none twice.
        let placed = [("w0", "SU315"), ("w1", "SU317"), ("w6", "SU310")];
        let mut s = shown_words(b, placed);
        for (w, name) in placed {
            assert_eq!(format!("w{}", at(&s, name)), w);
        }
        s.sort_unstable();
        assert_eq!(s, [0, 1, 2, 3, 4, 5, 6, 7]);
    }

    /// A simulated chip with this firmware version and feature register that
    /// answers the documented registers and refuses everything else, the way a
    /// test bus stands in for the card.
    fn sim_chip(mock: &MockBus, version: u16, features: u8) {
        let [lo, hi] = version.to_le_bytes();
        let mut regs: HashMap<u8, Vec<u8>> = HashMap::new();
        regs.insert(PINS_REGISTER, frame(LOADED));
        regs.insert(
            TOTAL_REGISTER,
            [11_900u16.to_be_bytes(), 24_930u16.to_be_bytes()].concat(),
        );
        regs.insert(
            TEMPS_REGISTER,
            IDLE_TEMPS.iter().flat_map(|v| v.to_be_bytes()).collect(),
        );
        for (r, b) in [
            (0x1E, lo),
            (0x1F, hi),
            (0x20, 0x15),
            (0x21, 0x89),
            (0xFC, 0x00),
            (0xFD, features),
        ] {
            regs.insert(r, vec![b]);
        }
        mock.attach(ADDRESS, move |op: &Op| match op {
            Op::ReadI2cBlock { cmd, len, .. } => match regs.get(cmd) {
                Some(b) if *len <= b.len() => Ok(Reply::Block(b[..*len].to_vec())),
                _ => Err(DeviceError::Protocol(format!("unexpected {op:?}"))),
            },
            other => Err(DeviceError::Protocol(format!("unexpected {other:?}"))),
        });
    }

    fn detector(mock: &MockBus) -> PowerDetector {
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[ADDRESS]).unwrap();
        let address = PciAddress {
            bus: 1,
            device: 0,
            function: 0,
        };
        PowerDetector::new(bus, find_card(&ASTRAL).unwrap(), Some(address), "x")
    }

    #[test]
    fn reads_only_and_only_at_its_address() {
        let mock = MockBus::new("NVAPI GPU 0 (PCI 01:00.0), I2C port 1");
        // Firmware 0x0512 with pins and the thermal map.
        sim_chip(&mock, 0x0512, 0x06);
        // The ENE controller shares the port; it must never be reached from here.
        mock.attach(0x67, |_: &Op| Ok(Reply::Byte(0)));
        let mut det = detector(&mock);
        assert_eq!(det.key, "pci-1-0-0");
        assert_eq!(det.location, "NVAPI GPU 0 (PCI 01:00.0), I2C port 1");
        let chip = det.identify().unwrap();
        assert_eq!(
            chip,
            Chip {
                version: 0x0512,
                features: 0x06
            }
        );
        assert_eq!(det.chip, Some(chip));
        assert_eq!(det.read_pins().unwrap()[3].amps, 8.34);
        assert!((det.read_total().unwrap() - 593.3).abs() < 0.1);
        let map = det.read_thermal_map().unwrap();
        assert_eq!(map.bottom, Some(48.8));
        // One-byte reads for the identification, as GPU Tweak III makes them.
        let read = |cmd, len| Op::ReadI2cBlock {
            addr: ADDRESS,
            cmd,
            len,
        };
        assert_eq!(
            mock.log(),
            vec![
                read(0x1E, 1),
                read(0x1F, 1),
                read(0xFC, 1),
                read(0xFD, 1),
                read(PINS_REGISTER, PINS_LEN),
                read(TOTAL_REGISTER, TOTAL_LEN),
                read(TEMPS_REGISTER, TEMPS_LEN),
            ]
        );
        assert!(
            mock.log()
                .iter()
                .all(|op| !op.is_write() && op.addr() == ADDRESS)
        );
    }

    #[test]
    fn older_firmware_must_read_its_chip_id() {
        let mock = MockBus::new("gpu");
        // Firmware 0x0505: the chip id is read instead of the features.
        sim_chip(&mock, 0x0505, 0x00);
        let mut det = detector(&mock);
        assert_eq!(det.identify().unwrap().features, 0x0F);
        let cmds: Vec<u8> = mock
            .log()
            .iter()
            .map(|op| match op {
                Op::ReadI2cBlock { cmd, .. } => *cmd,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(cmds, [0x1E, 0x1F, 0x20, 0x21]);
        // Something else at 0x2B: not read.
        let mock = MockBus::new("gpu");
        mock.attach(ADDRESS, |_: &Op| Ok(Reply::Block(vec![0])));
        let mut det = detector(&mock);
        assert!(matches!(det.identify(), Err(DeviceError::Protocol(_))));
        assert_eq!(det.chip, None);
    }

    #[test]
    fn a_bad_frame_is_an_error_not_a_reading() {
        let mock = MockBus::new("gpu");
        mock.attach(ADDRESS, |_: &Op| Ok(Reply::Block(vec![0; PINS_LEN])));
        let bus = SharedBus::spawn(Box::new(mock), &[ADDRESS]).unwrap();
        let det = PowerDetector::new(bus, &CARDS[0], None, "i2c-4");
        assert_eq!(det.key, "i2c-4");
        assert!(matches!(det.read_pins(), Err(DeviceError::Protocol(_))));
        // A short answer is an error too, not a panic.
        let mock = MockBus::new("gpu");
        mock.attach(ADDRESS, |_: &Op| Ok(Reply::Block(Vec::new())));
        let bus = SharedBus::spawn(Box::new(mock), &[ADDRESS]).unwrap();
        let det = PowerDetector::new(bus, &CARDS[0], None, "i2c-4");
        assert!(det.read_id_registers().is_err());
    }
}

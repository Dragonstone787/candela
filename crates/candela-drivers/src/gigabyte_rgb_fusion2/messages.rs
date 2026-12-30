//! The requests of section 6, byte for byte as section 4 lays them out, and the
//! colour orders of section 4.8. Nothing here sends anything: every message goes
//! through the gate (`gate.rs`) on its way out.

use candela_core::Rgb;

/// Every request and every block: feature report 0xCC, 64 bytes with the id
/// (section 3). Unused bytes are zero.
pub(super) const REPORT_ID: u8 = 0xCC;
pub(super) const LEN: usize = 64;
pub(super) type Message = [u8; LEN];

/// The code of a slot message for several slots at once, with the OR of their
/// bits as its mask (section 9.1).
pub(super) const EVERY_SLOT: u8 = 0x20;

/// Command bytes (byte 1) of the requests that aren't a slot or an output.
pub(super) const IDENTIFY: u8 = 0x60;
pub(super) const SECOND_BLOCK: u8 = 0x61;
pub(super) const APPLY: u8 = 0x28;
pub(super) const PER_LED_SWITCH: u8 = 0x32;

/// Effect types (byte 11 of a slot message, 4.4) Candela uses.
pub(super) const EFFECT_STATIC: u8 = 0x01;
pub(super) const EFFECT_COLOUR_CYCLE: u8 = 0x04;
/// The brightness byte (offset 12) of a static colour: Candela sends full
/// brightness and dims by scaling the colour (4.4).
pub(super) const BRIGHTNESS_FULL: u8 = 0xFF;

/// Offsets 11 to 33 of the colour-cycle message (section 6, settings as captured
/// from Gigabyte's app on an IT8297): effect 4 at brightness 0xFF, no colours,
/// times 1400, 1200 and 500 ms, 7 colours, then settings 01 and 02.
pub(super) const COLOUR_CYCLE: [u8; 23] = [
    EFFECT_COLOUR_CYCLE,
    BRIGHTNESS_FULL,
    0x00,
    0x00,
    0x00,
    0x00,
    0x00,
    0x00,
    0x00,
    0x00,
    0x00,
    0x78,
    0x05,
    0xB0,
    0x04,
    0xF4,
    0x01,
    0x00,
    0x00,
    0x07,
    0x01,
    0x02,
    0x00,
];
/// Where [`COLOUR_CYCLE`] starts in the message.
pub(super) const COLOUR_CYCLE_AT: usize = 11;

/// Per-LED data carries at most 19 LEDs (57 bytes) per message (4.7).
pub(super) const LEDS_PER_MESSAGE: usize = 19;

/// A request with its command byte and nothing else.
fn request(command: u8) -> Message {
    let mut m = [0; LEN];
    m[0] = REPORT_ID;
    m[1] = command;
    m
}

fn put_mask(m: &mut Message, mask: u32) {
    m[2..6].copy_from_slice(&mask.to_le_bytes());
}

/// `CC 60`: the identification; the block is read next (4.2).
pub(super) fn identify() -> Message {
    request(IDENTIFY)
}

/// `CC 61`: the IT5711's second block, read next (4.3).
pub(super) fn second_block() -> Message {
    request(SECOND_BLOCK)
}

/// `CC <code>` and nothing else: clears one slot (section 6).
pub(super) fn clear_slot(code: u8) -> Message {
    request(code)
}

/// A static colour for the slots of `mask` under `code` (4.4), at full
/// brightness, with no fade: `colour` is the three bytes for offsets 14–16, blue,
/// green and red unless the user chose another order for the zone.
pub(super) fn static_colour(code: u8, mask: u32, colour: [u8; 3]) -> Message {
    let mut m = request(code);
    put_mask(&mut m, mask);
    m[11] = EFFECT_STATIC;
    m[12] = BRIGHTNESS_FULL;
    m[14..17].copy_from_slice(&colour);
    m
}

/// The built-in colour cycle for the slots of `mask` under `code` (section 6),
/// run from the controller's RAM.
pub(super) fn colour_cycle(code: u8, mask: u32) -> Message {
    let mut m = request(code);
    put_mask(&mut m, mask);
    m[COLOUR_CYCLE_AT..COLOUR_CYCLE_AT + COLOUR_CYCLE.len()].copy_from_slice(&COLOUR_CYCLE);
    m
}

/// `CC 28 <mask>`: starts what the slot messages for `mask` prepared (4.5).
pub(super) fn apply(mask: u32) -> Message {
    let mut m = request(APPLY);
    put_mask(&mut m, mask);
    m
}

/// `CC 32 <bits>`: the outputs that show per-LED data, all of them at once (4.6).
pub(super) fn per_led_switch(bits: u8) -> Message {
    let mut m = request(PER_LED_SWITCH);
    m[2] = bits;
    m
}

/// Per-LED data for the output with byte `output`: `colours` (at most 19, each
/// already in the output's order) for the LEDs from `first` on (4.7).
pub(super) fn per_led(output: u8, first: usize, colours: &[[u8; 3]]) -> Message {
    let mut m = request(output);
    let offset = u16::try_from(3 * first).unwrap_or(u16::MAX);
    m[2..4].copy_from_slice(&offset.to_le_bytes());
    let colours = &colours[..colours.len().min(LEDS_PER_MESSAGE)];
    m[4] = (3 * colours.len()) as u8;
    for (i, c) in colours.iter().enumerate() {
        m[5 + 3 * i..8 + 3 * i].copy_from_slice(c);
    }
    m
}

/// A whole chain's per-LED data: LEDs 0 … n−1, 19 per message (4.7).
pub(super) fn per_led_chain(output: u8, colours: &[[u8; 3]]) -> Vec<Message> {
    colours
        .chunks(LEDS_PER_MESSAGE)
        .enumerate()
        .map(|(k, chunk)| per_led(output, k * LEDS_PER_MESSAGE, chunk))
        .collect()
}

/// Red, green or blue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Primary {
    Red,
    Green,
    Blue,
}

/// Which primary each of an LED's three bytes carries, first byte first (4.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Order(pub(super) [Primary; 3]);

impl Order {
    pub(super) const RGB: Order = Order([Primary::Red, Primary::Green, Primary::Blue]);
    pub(super) const RBG: Order = Order([Primary::Red, Primary::Blue, Primary::Green]);
    pub(super) const GRB: Order = Order([Primary::Green, Primary::Red, Primary::Blue]);
    pub(super) const GBR: Order = Order([Primary::Green, Primary::Blue, Primary::Red]);
    pub(super) const BRG: Order = Order([Primary::Blue, Primary::Red, Primary::Green]);
    pub(super) const BGR: Order = Order([Primary::Blue, Primary::Green, Primary::Red]);
    pub(super) const ALL: [Order; 6] = [
        Order::RGB,
        Order::RBG,
        Order::GRB,
        Order::GBR,
        Order::BRG,
        Order::BGR,
    ];

    /// An addressable output whose word is zero (or not a word at all): G, R, B
    /// (4.8; question 18 for words that aren't a permutation).
    pub(super) const ADDRESSABLE: Order = Order::GRB;
    /// Slot messages: blue, green, red at offsets 14–16, whatever the words say (4.4).
    pub(super) const SLOT: Order = Order::BGR;

    /// The order a byte-order word gives: byte 0 is where blue goes, byte 1 green,
    /// byte 2 red, byte 3 is 0 (4.8). `None` for a zero word and for anything that
    /// isn't a permutation of 0, 1 and 2. Two rows of section 4.8's table say the
    /// opposite of this rule for `01 00 02 00` and `00 02 01 00`; the rule is
    /// followed (question 17).
    pub(super) fn from_word(word: [u8; 4]) -> Option<Order> {
        let [blue, green, red, rest] = word;
        if rest != 0 {
            return None;
        }
        let mut at: [Option<Primary>; 3] = [None; 3];
        for (position, primary) in [
            (blue, Primary::Blue),
            (green, Primary::Green),
            (red, Primary::Red),
        ] {
            let place = at.get_mut(usize::from(position))?;
            if place.is_some() {
                return None;
            }
            *place = Some(primary);
        }
        Some(Order([at[0]?, at[1]?, at[2]?]))
    }

    /// One LED's three bytes in this order.
    pub(super) fn pack(self, c: Rgb) -> [u8; 3] {
        self.0.map(|p| match p {
            Primary::Red => c.r,
            Primary::Green => c.g,
            Primary::Blue => c.b,
        })
    }

    /// "G, R, B".
    pub(super) fn label(self) -> &'static str {
        match self {
            Order::RGB => "R, G, B",
            Order::RBG => "R, B, G",
            Order::GRB => "G, R, B",
            Order::GBR => "G, B, R",
            Order::BRG => "B, R, G",
            _ => "B, G, R",
        }
    }

    pub(super) fn from_label(label: &str) -> Option<Order> {
        Order::ALL.into_iter().find(|o| o.label() == label)
    }
}

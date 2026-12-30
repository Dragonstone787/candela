//! Zotac's RTX 30 and 40 cards (Z2): the settings of the card's zones together
//! ([`super::zones`]) in one plain write of 21 bytes, for each of the two sets.
//!
//! `A0 01 00 00 00 set zone mode R G B speed brightness way 00 sync circuit` and four
//! zeros. `A0 F1` asks for the version, `A0 F0` for the settings of a zone; the answer
//! is read from register `A0` a moment later.
//!
//! Each packet is read back. A card that didn't take one shows an error, and isn't told
//! the same again. The longer form with a number and a sum that Zotac's program sends
//! two versions is FireStorm's alone, and no longer goes out (the third check, item 62).
//!
//! While the lighting is switched off a packet only switches it on. So the first one
//! goes out twice then, where OpenRGB sends a packet that only switches on: that comes
//! to the same.

use super::zones::{Found, Layout, Part, Setting};
use super::{Known, layout, text};
use crate::bus::{Op, SharedBus};
use crate::card_light::{Card, Lighting, Link, unidentified};
use candela_core::{
    DeviceError, DeviceResult, OwnEffect, OwnKind, OwnPlay, Rgb, ZoneInfo, ZoneLayout,
};
use std::cell::Cell;
use std::time::Duration;

const COMMAND: u8 = 0xA0;
const REPLY: usize = 32;

/// Between a question and its answer (section 8), and so between any two transfers.
const GAP: Duration = Duration::from_millis(100);

/// The versions that OpenRGB knows, by their whole text (section 9, as corrected in the
/// third check): N653A has one zone there and N675A five and a strip. N513E, N666E and
/// N696A, and Manli's N675M, aren't among them.
const VERSIONS: &[(&str, Layout)] = &[
    ("N653E-1013", Layout::of(2)),
    ("N653A-1013", Layout::of(1)),
    ("N612E-1011", Layout::of(2)),
    ("N612A-1012", Layout::of(2)),
    ("N617E-1011", Layout::of(3)),
    ("N618E-1013", Layout::with_strip(4)),
    ("N618A-1015", Layout::with_strip(4)),
    ("N696E-1040", Layout::of(1)),
    ("N675E-1019", Layout::with_strip(1)),
    ("N675E-1062", Layout::with_strip(1)),
    ("N675A-1019", Layout::with_strip(5)),
    ("N675A-1062", Layout::with_strip(5)),
];

fn write(addr: u8, data: &[u8]) -> Op {
    Op::I2cWrite {
        addr,
        data: data.to_vec(),
    }
}

fn version_question(addr: u8) -> Op {
    write(addr, &[COMMAND, 0xF1, 0, 0, 0, 0, 0, 0])
}

fn state_question(addr: u8, set: u8, zone: u8) -> Op {
    write(addr, &[COMMAND, 0xF0, 0, 0, 0, set, zone, 0])
}

fn answer(addr: u8, len: usize) -> Op {
    Op::ReadI2cBlock {
        addr,
        cmd: COMMAND,
        len,
    }
}

fn anyone(addr: u8) -> Op {
    Op::I2cRead { addr, len: REPLY }
}

fn packet(part: &Part) -> [u8; 21] {
    let s = part.setting;
    let c = s.colour;
    let mut bytes = [0; 21];
    bytes[..2].copy_from_slice(&[COMMAND, 0x01]);
    bytes[5..14].copy_from_slice(&[
        part.set, part.zone, s.mode, c.r, c.g, c.b, s.speed, s.bright, s.way,
    ]);
    bytes[15..17].copy_from_slice(&[part.sync, s.circuit()]);
    bytes
}

/// What a packet is for. `None` for every other write.
fn part(data: &[u8]) -> Option<Part> {
    let &[
        _,
        _,
        _,
        _,
        _,
        set,
        zone,
        mode,
        r,
        g,
        b,
        speed,
        bright,
        way,
        _,
        sync,
        ..,
    ] = data
    else {
        return None;
    };
    let part = Part {
        set,
        zone,
        sync,
        setting: Setting {
            mode,
            colour: Rgb::new(r, g, b),
            speed,
            bright,
            way,
        },
    };
    (data == packet(&part) && part.is_known()).then_some(part)
}

/// The allow-list, one transfer at a time: the questions, their answers, and packets
/// with settings that Candela gives, to the card's zones together.
pub(super) fn allowed(addr: u8, ops: &[Op]) -> bool {
    let [op] = ops else {
        return false;
    };
    let known = match op {
        Op::I2cWrite { data, .. } => match data[..] {
            [_, _, _, _, _, set, zone, _] => {
                *op == version_question(addr)
                    || (set <= 1 && zone <= 6 && *op == state_question(addr, set, zone))
            }
            _ => part(data).is_some(),
        },
        _ => *op == anyone(addr) || *op == answer(addr, REPLY),
    };
    known && op.addr() == addr
}

/// Reads what the card has for a zone of a set.
fn state(link: &Link, set: u8, zone: u8) -> DeviceResult<Found> {
    link.run(vec![state_question(link.addr, set, zone)])?;
    let reply = link.read(vec![answer(link.addr, REPLY)])?;
    // The packet from its second byte on.
    let &[
        on,
        _,
        _,
        _,
        _,
        _,
        mode,
        r,
        g,
        b,
        speed,
        bright,
        way,
        _,
        sync,
        ..,
    ] = reply.as_slice()
    else {
        return Err(DeviceError::Protocol("a short answer".into()));
    };
    let setting = Setting {
        mode,
        colour: Rgb::new(r, g, b),
        speed,
        bright,
        way,
    };
    Ok(Found {
        on: on != 0x00,
        sync,
        setting: setting.as_seen(),
    })
}

/// Asks for the version. Whoever sits at the address has to answer a read first.
pub(super) fn identify(bus: &SharedBus, card: &Card) -> Result<Known, String> {
    let addr = card.address;
    let link = Link::new(bus, addr, allowed, GAP);
    let told = link
        .read(vec![anyone(addr)])
        .and_then(|_| link.run(vec![version_question(addr)]))
        .and_then(|_| link.read(vec![answer(addr, REPLY)]))
        .map_err(|e| unidentified(card.name, Some(&e)))?;
    tracing::info!("{}: version {told:02X?}", card.name);
    let told = text(&told);
    let layout = layout(card, &told, VERSIONS)?;
    Ok(Known {
        link,
        // One for the user too: they all get the same.
        zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
        lighting: Box::new(Packets {
            addr,
            layout,
            off: Cell::new(false),
            refused: Cell::new(None),
        }),
        firmware: Some(told),
        // A packet switches it on.
        on: true,
    })
}

struct Packets {
    addr: u8,
    layout: Layout,
    /// The lighting was found switched off.
    off: Cell<bool>,
    /// What the card didn't take, and so isn't told again.
    refused: Cell<Option<Part>>,
}

impl Packets {
    fn commands(&self, parts: &[Part]) -> Vec<Vec<Op>> {
        let command = |part| vec![write(self.addr, &packet(part))];
        parts.iter().map(command).collect()
    }

    /// Whether the card took `part`. What it tells under the number for all zones isn't
    /// known (question 48): there a zone that shows it will do.
    fn has(&self, link: &Link, part: &Part) -> DeviceResult<bool> {
        let shows =
            |zone| Ok::<_, DeviceError>(state(link, part.set, zone)?.setting == Some(part.setting));
        Ok(shows(part.zone)? || shows(0)?)
    }
}

impl Lighting for Packets {
    fn show(&self, colours: &[Rgb], _shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        self.commands(&self.layout.show(colours))
    }

    fn own_effects(&self) -> Vec<OwnEffect> {
        self.layout.own_effects()
    }

    fn play(&self, kind: OwnKind, play: &OwnPlay) -> Vec<Vec<Op>> {
        self.commands(&self.layout.play(kind, play))
    }

    fn keeps_every_change(&self) -> bool {
        true
    }

    /// The idle and the load set, and one more when the lighting was switched off.
    fn stored_per_change(&self) -> u32 {
        3
    }

    fn look(&self, link: &Link) -> DeviceResult<Vec<Vec<Op>>> {
        let found = self.layout.look(|set, zone| state(link, set, zone));
        self.off.set(matches!(found, Ok(None)));
        Ok(self.commands(&found.ok().flatten().unwrap_or_default()))
    }

    fn send(&self, link: &Link, ops: &[Op]) -> DeviceResult<()> {
        let plain = || link.run(ops.to_vec()).map(|_| ());
        let told = match ops {
            [Op::I2cWrite { data, .. }] => part(data),
            _ => None,
        };
        let Some(part) = told else {
            // No packet of Candela's: the allow-list refuses it.
            return plain();
        };
        if self.refused.get() != Some(part) {
            if self.off.take() {
                plain()?;
            }
            plain()?;
            if self.has(link, &part)? {
                return Ok(());
            }
        }
        self.refused.set(Some(part));
        Err(DeviceError::Io("the card didn't take its lighting".into()))
    }
}

//! Zotac's RTX 20 cards (Z1): one colour for the whole card.
//!
//! Every command is a plain write of eight bytes, `A0 00 mode R G B 00 speed`, and
//! after each the 32 bytes of the state are read and thrown away: without that the
//! controller seems to hang when its mode changes. The seventh byte is the brightness,
//! which works on one of its two kinds only: OpenRGB always sends 0x00 there, and so does
//! Candela since the third check (item 61; before, FireStorm's 0x64). The colour is
//! dimmed instead.
//!
//! The state (a plain read of 32 bytes, as OpenRGB reads it) says what the card has and
//! which kind it is; reading it needs no write. Mode 0x02, which runs through the whole
//! spectrum, is what OpenRGB calls a rainbow wave: on one lit part it looks like a hue
//! cycle.

use super::{Known, switched_off};
use crate::bus::{Op, SharedBus};
use crate::card_light::{Card, Lighting, Link, own, speed, unidentified};
use candela_core::{DeviceResult, OwnEffect, OwnKind, OwnPlay, Rgb, ZoneInfo, ZoneLayout};
use std::time::Duration;

const COMMAND: u8 = 0xA0;
const STATE_LEN: usize = 32;

const STILL: u8 = 0x00;
const RAINBOW: u8 = 0x02;
const BREATHING: u8 = 0x03;

/// The seventh byte, OpenRGB's.
const BRIGHTNESS: u8 = 0x00;
/// From 0x00, the fastest.
const SLOWEST: u8 = 0x09;
const USUAL: u8 = 0x04;

/// The command for a mode, and the read that has to follow.
fn told(addr: u8, mode: u8, c: Rgb, speed: u8) -> Vec<Op> {
    let data = vec![COMMAND, 0x00, mode, c.r, c.g, c.b, BRIGHTNESS, speed];
    [vec![Op::I2cWrite { addr, data }], state(addr)].concat()
}

fn state(addr: u8) -> Vec<Op> {
    vec![Op::I2cRead {
        addr,
        len: STATE_LEN,
    }]
}

/// The allow-list: the state, or one of the three modes with the read after it.
pub(super) fn allowed(addr: u8, ops: &[Op]) -> bool {
    let Some(Op::I2cWrite { data, .. }) = ops.first() else {
        return ops == state(addr);
    };
    let &[_, _, mode, r, g, b, _, speed] = data.as_slice() else {
        return false;
    };
    let c = Rgb::new(r, g, b);
    let known = match mode {
        STILL => speed == USUAL,
        BREATHING => speed <= SLOWEST,
        RAINBOW => speed <= SLOWEST && c == Rgb::BLACK,
        _ => false,
    };
    known && ops == told(addr, mode, c, speed)
}

/// Whether the controller is the kind that takes a brightness, if this is a state of
/// one at all. The other kind has a weak mark, so its mode and speed must fit too.
fn takes_brightness(state: &[u8]) -> Option<bool> {
    if state.len() != STATE_LEN || state[0] == 0xFF {
        return None;
    }
    let lettered = state[20..25] == *b"N600E";
    let marked = state[28] == 0x01 && state[0] <= 0x04 && state[5] <= SLOWEST;
    (lettered || marked).then_some(lettered)
}

fn is_on(state: &[u8]) -> bool {
    state[12] != 0x00
}

pub(super) fn identify(bus: &SharedBus, card: &Card) -> Result<Known, String> {
    let addr = card.address;
    let link = Link::new(bus, addr, allowed, Duration::ZERO);
    let state = link
        .read(state(addr))
        .map_err(|e| unidentified(card.name, Some(&e)))?;
    tracing::info!("{}: state {state:02X?}", card.name);
    let Some(takes_brightness) = takes_brightness(&state) else {
        return Err(unidentified(card.name, None));
    };
    Ok(Known {
        link,
        lighting: Box::new(OneColour {
            addr,
            takes_brightness,
        }),
        zones: vec![ZoneInfo::new("Card", 1, ZoneLayout::Single)],
        firmware: takes_brightness.then(|| "N600E".into()),
        on: is_on(&state),
    })
}

struct OneColour {
    addr: u8,
    takes_brightness: bool,
}

impl Lighting for OneColour {
    fn show(&self, colours: &[Rgb], _shown: Option<&[Rgb]>) -> Vec<Vec<Op>> {
        colours
            .iter()
            .map(|&c| told(self.addr, STILL, c, USUAL))
            .collect()
    }

    fn own_effects(&self) -> Vec<OwnEffect> {
        vec![
            own(OwnKind::Breathing, 1),
            own(OwnKind::RainbowWave, 0).always_bright(),
        ]
    }

    fn play(&self, kind: OwnKind, play: &OwnPlay) -> Vec<Vec<Op>> {
        let speed = speed(kind, play.round, [SLOWEST, USUAL, 0x00]);
        let (mode, c) = match (kind, play.colours.first()) {
            (OwnKind::Breathing, Some(c)) => (BREATHING, c.scaled(play.brightness)),
            (OwnKind::RainbowWave, _) => (RAINBOW, Rgb::BLACK),
            _ => return Vec::new(),
        };
        vec![told(self.addr, mode, c, speed)]
    }

    fn keeps_every_change(&self) -> bool {
        true
    }

    /// Fails when the card can't be read: the read that has to follow the last packet may
    /// be the one that failed, and another packet could hang the controller then.
    fn look(&self, link: &Link) -> DeviceResult<Vec<Vec<Op>>> {
        let state = link.read(state(self.addr))?;
        if takes_brightness(&state) != Some(self.takes_brightness) {
            return Ok(Vec::new());
        }
        if !is_on(&state) {
            return switched_off();
        }
        let c = Rgb::new(state[1], state[2], state[3]);
        let (bright, speed) = (state[4], state[5]);
        // What does nothing in a mode doesn't count.
        let as_sent = !self.takes_brightness || bright == BRIGHTNESS;
        let has = match state[0] {
            STILL if as_sent => told(self.addr, STILL, c, USUAL),
            BREATHING if as_sent => told(self.addr, BREATHING, c, speed),
            RAINBOW => told(self.addr, RAINBOW, Rgb::BLACK, speed),
            _ => return Ok(Vec::new()),
        };
        Ok(vec![has])
    }
}

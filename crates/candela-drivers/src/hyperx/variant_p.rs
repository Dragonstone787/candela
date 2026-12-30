//! Variant P (sections 3.3 and 4.4): feature report 7, 264 bytes, write only.
//! The Elite RGB and FPS RGB take three key planes (and the Elite RGB its extra
//! block), the Surge its ring block, the FPS Pro, Core and Raid one message with
//! their colours.

use super::layout::{EXTRA, EXTRA_BLOCK, PLANE_KEYS, SURGE_LOGO};
use super::models::Planes;
use super::{Pipe, Report};
use candela_core::Rgb;

/// The buffer, report id 07 included.
pub(super) const LEN: usize = 264;
const ID: u8 = 0x07;
/// Byte 3 of the plane messages and byte 8 of the colour message: OR's A0
/// (open question 4).
const A0: u8 = 0xA0;
/// The Surge's ring: red from 08, green from 28, blue from 48; its logo at 6C.
const RING_SLOTS: usize = 32;
const RED: usize = 0x08;
const GREEN: usize = 0x28;
const BLUE: usize = 0x48;
const LOGO: usize = 0x6C;

fn report(head: &[u8]) -> Report {
    let mut bytes = vec![0u8; LEN];
    bytes[..head.len()].copy_from_slice(head);
    Report {
        pipe: Pipe::Feature,
        bytes,
    }
}

fn at(colours: &[Rgb], address: u16) -> Rgb {
    colours
        .get(usize::from(address))
        .copied()
        .unwrap_or(Rgb::BLACK)
}

/// Key plane `plane` (1 red, 2 green, 3 blue): each key's component at its
/// offset (section 9.7).
pub(super) fn plane(plane: u8, colours: &[Rgb]) -> Report {
    let mut r = report(&[ID, 0x16, plane, A0]);
    for &(offset, _) in PLANE_KEYS {
        let c = at(colours, offset);
        r.bytes[usize::from(offset)] = match plane {
            1 => c.r,
            2 => c.g,
            _ => c.b,
        };
    }
    r
}

/// The Elite RGB's extra block: the light bar and the media keys, each colour
/// at its own three offsets.
pub(super) fn extra(colours: &[Rgb]) -> Report {
    let mut r = report(&[ID, 0x16, 0x04, A0]);
    for (n, offsets) in EXTRA_BLOCK.iter().enumerate() {
        let c = at(colours, EXTRA + n as u16);
        for (&o, v) in offsets.iter().zip([c.r, c.g, c.b]) {
            r.bytes[usize::from(o)] = v;
        }
    }
    r
}

/// The Surge's ring block: ring slot k's red at 08 + k, green at 28 + k, blue
/// at 48 + k; the logo at 6C–6E.
pub(super) fn ring(colours: &[Rgb]) -> Report {
    let mut r = report(&[ID, 0x14, 0x00, A0]);
    for k in 0..RING_SLOTS {
        let c = at(colours, k as u16);
        r.bytes[RED + k] = c.r;
        r.bytes[GREEN + k] = c.g;
        r.bytes[BLUE + k] = c.b;
    }
    let logo = at(colours, SURGE_LOGO);
    r.bytes[LOGO..LOGO + 3].copy_from_slice(&[logo.r, logo.g, logo.b]);
    r
}

/// The one-message mice: `07 0A`, the first zone's colour, the second's (the
/// Raid's logo; 00 on the others), A0.
pub(super) fn colour(two: bool, colours: &[Rgb]) -> Report {
    let a = at(colours, 0);
    let b = if two { at(colours, 1) } else { Rgb::BLACK };
    report(&[ID, 0x0A, a.r, a.g, a.b, b.r, b.g, b.b, A0])
}

/// The messages of one frame, in the order section 7.3 gives.
pub(super) fn frame(p: &Planes, colours: &[Rgb]) -> Vec<Report> {
    match *p {
        Planes::Keys { extra: e } => {
            let mut out: Vec<Report> = (1..=3).map(|n| plane(n, colours)).collect();
            if e {
                out.push(extra(colours));
            }
            out
        }
        Planes::Ring => vec![ring(colours)],
        Planes::Colour { two } => vec![colour(two, colours)],
    }
}

/// Section 11 for variant P: only the four messages of section 4.4, each the
/// device's own, with data at its LEDs' offsets and nothing elsewhere.
pub(super) fn check(p: &Planes, r: &Report) -> Result<(), String> {
    if r.pipe != Pipe::Feature || r.bytes.len() != LEN || r.bytes[0] != ID {
        return Err("variant P sends feature report 07 of 264 bytes only".into());
    }
    let b = &r.bytes;
    let only =
        |allowed: &dyn Fn(usize) -> bool, from: usize| (from..LEN).all(|i| b[i] == 0 || allowed(i));
    let refused = || {
        Err(format!(
            "07 {:02X} {:02X} {:02X}: this device takes only its own messages of section 4.4 \
             (07 01, 07 02, 07 03, 07 06 and 07 07 belong to its profiles)",
            b[1], b[2], b[3]
        ))
    };
    match (*p, b[1], b[2], b[3]) {
        (Planes::Keys { .. }, 0x16, 1..=3, A0) => {
            let key = |i: usize| PLANE_KEYS.iter().any(|&(o, _)| usize::from(o) == i);
            if only(&key, 4) {
                Ok(())
            } else {
                Err("a key plane carries values at its keys' offsets only".into())
            }
        }
        (Planes::Keys { extra: true }, 0x16, 0x04, A0) => {
            let led = |i: usize| EXTRA_BLOCK.iter().flatten().any(|&o| usize::from(o) == i);
            if only(&led, 4) {
                Ok(())
            } else {
                Err("the extra block carries values at its LEDs' offsets only".into())
            }
        }
        (Planes::Ring, 0x14, 0x00, A0) => {
            let led =
                |i: usize| (RED..BLUE + RING_SLOTS).contains(&i) || (LOGO..LOGO + 3).contains(&i);
            if only(&led, 4) {
                Ok(())
            } else {
                Err("the ring block carries values at its ring and logo only".into())
            }
        }
        (Planes::Colour { two }, 0x0A, _, _) => {
            let second = two || b[5..8].iter().all(|&x| x == 0);
            if b[8] == A0 && second && only(&|_| false, 9) {
                Ok(())
            } else {
                Err("the colour message is 07 0A, its colours, A0 and nothing else".into())
            }
        }
        _ => refused(),
    }
}

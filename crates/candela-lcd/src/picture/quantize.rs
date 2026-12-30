//! Palettes for GIF frames: at most 256 colours a frame.

use std::collections::HashMap;

const CLEAR: [u8; 4] = [0, 0, 0, 0];

/// A pixel as a GIF can hold it: clear (alpha under 128) or opaque.
fn gif_pixel(p: &[u8]) -> [u8; 4] {
    if p[3] < 128 { CLEAR } else { [p[0], p[1], p[2], 255] }
}

/// Turns RGBA pixels (straight alpha) into a palette and an index a pixel: the
/// exact colours when there are at most 256, otherwise 256 picked by NeuQuant
/// (255 and one clear entry when some pixels are clear).
pub(crate) fn index(rgba: &[u8]) -> (Vec<[u8; 4]>, Vec<u8>) {
    if let Some(exact) = exact(rgba) {
        return exact;
    }
    let opaque: Vec<u8> = rgba
        .chunks_exact(4)
        .filter(|p| p[3] >= 128)
        .flat_map(|p| [p[0], p[1], p[2], 255])
        .collect();
    let any_clear = opaque.len() < rgba.len();
    let nq = color_quant::NeuQuant::new(10, if any_clear { 255 } else { 256 }, &opaque);
    let mut palette: Vec<[u8; 4]> = nq
        .color_map_rgba()
        .chunks_exact(4)
        .map(|c| [c[0], c[1], c[2], 255])
        .collect();
    let clear = palette.len().min(255) as u8;
    if any_clear {
        palette.push(CLEAR);
    }
    let indices = rgba
        .chunks_exact(4)
        .map(|p| {
            if p[3] < 128 {
                clear
            } else {
                nq.index_of(&[p[0], p[1], p[2], 255]) as u8
            }
        })
        .collect();
    (palette, indices)
}

/// The exact palette, if there are at most 256 colours.
fn exact(rgba: &[u8]) -> Option<(Vec<[u8; 4]>, Vec<u8>)> {
    let mut palette: Vec<[u8; 4]> = Vec::new();
    let mut lookup: HashMap<[u8; 4], u8> = HashMap::new();
    let mut indices = Vec::with_capacity(rgba.len() / 4);
    let mut last: Option<([u8; 4], u8)> = None;
    for p in rgba.chunks_exact(4) {
        let c = gif_pixel(p);
        let i = match last {
            Some((l, i)) if l == c => i,
            _ => match lookup.get(&c) {
                Some(&i) => i,
                None if palette.len() == 256 => return None,
                None => {
                    let i = palette.len() as u8;
                    palette.push(c);
                    lookup.insert(c, i);
                    i
                }
            },
        };
        last = Some((c, i));
        indices.push(i);
    }
    Some((palette, indices))
}

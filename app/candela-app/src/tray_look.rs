//! Candela's own icon in the tray, by how things are: in colour while it lights, grey
//! while the lights are off or the service doesn't run, and with an amber dot while an
//! alert is on. Drawn from the program's icon, so there is one picture to keep; what
//! it means is in the tooltip (`model::tooltip`).

/// How the icon looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// The lights are off, or nothing drives them.
    pub grey: bool,
    /// Something needs a look.
    pub dot: bool,
}

/// An alert's amber: the dot, and the value drawn as the icon (`win/tray_value.rs`)
/// on a dark taskbar.
pub const AMBER: [u8; 3] = [0xFF, 0xB0, 0x20];
/// The same on a light taskbar.
pub const AMBER_ON_LIGHT: [u8; 3] = [0xB3, 0x5A, 0x00];

/// The pixels (RGBA, straight alpha, top row first) and the side of a picture as an
/// icon keeps it: a 32-bit bitmap with its header, rows from the bottom, the mask after
/// them. `None` for anything else (the 256-pixel one is a PNG).
fn pixels(picture: &[u8]) -> Option<(usize, Vec<u8>)> {
    let u32_at = |i: usize| Some(u32::from_le_bytes(picture.get(i..i + 4)?.try_into().ok()?) as usize);
    let (header, side) = (u32_at(0)?, u32_at(4)?);
    let bits = u16::from_le_bytes(picture.get(14..16)?.try_into().ok()?);
    // The height counts the mask too.
    if header != 40 || bits != 32 || !(8..=128).contains(&side) || u32_at(8)? != side * 2 {
        return None;
    }
    let bgra = picture.get(header..header + side * side * 4)?;
    let mut out = Vec::with_capacity(bgra.len());
    for row in bgra.chunks_exact(side * 4).rev() {
        out.extend(row.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
    }
    Some((side, out))
}

/// The icon's `picture` in `look`: its side and pixels (RGBA, straight alpha).
pub fn draw(picture: &[u8], look: Look) -> Option<(usize, Vec<u8>)> {
    let (side, mut px) = pixels(picture)?;
    if look.grey {
        for p in px.chunks_exact_mut(4) {
            // Its light (Rec. 709), a little less of it: a flame that is out.
            let light = 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]);
            // The dark tile stays as dark as it is.
            p[..3].fill((light * 0.8).max(light.min(24.0)) as u8);
        }
    }
    if look.dot {
        // At the bottom right, with a clear ring around it so it stands off the tile.
        let r = side as f32 * 0.23;
        let c = side as f32 - r - side as f32 * 0.02;
        for y in 0..side {
            for x in 0..side {
                let p = &mut px[(y * side + x) * 4..][..4];
                let away = ((x as f32 + 0.5 - c).powi(2) + (y as f32 + 0.5 - c).powi(2)).sqrt();
                let ring = (r + side as f32 * 0.07 + 0.5 - away).clamp(0.0, 1.0);
                p[3] = (f32::from(p[3]) * (1.0 - ring)) as u8;
                let dot = (r + 0.5 - away).clamp(0.0, 1.0);
                if dot > 0.0 {
                    p[..3].copy_from_slice(&AMBER);
                    p[3] = p[3].max((dot * 255.0) as u8);
                }
            }
        }
    }
    Some((side, px))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pictures of the program's icon, as Windows gives them.
    fn pictures() -> Vec<Vec<u8>> {
        let ico = include_bytes!("../resources/candela.ico");
        let count = usize::from(u16::from_le_bytes([ico[4], ico[5]]));
        let at = |i: usize| u32::from_le_bytes(ico[i..i + 4].try_into().unwrap()) as usize;
        (0..count).map(|i| ico[at(18 + 16 * i)..][..at(14 + 16 * i)].to_vec()).collect()
    }

    fn at(px: &[u8], side: usize, x: usize, y: usize) -> [u8; 4] {
        px[(y * side + x) * 4..][..4].try_into().unwrap()
    }

    #[test]
    fn the_icon_in_every_size_and_look() {
        let mut sizes = Vec::new();
        for picture in pictures() {
            let Some((side, plain)) = draw(&picture, Look::default()) else {
                assert!(picture.starts_with(b"\x89PNG"), "only the largest is a PNG");
                continue;
            };
            sizes.push(side);
            assert_eq!(plain.len(), side * side * 4);
            // The flame's base is coloured and the right way up: more light below the middle than above it.
            let colourful = |px: &[u8]| px.chunks(4).filter(|p| p[3] > 200 && p[..3].iter().max().unwrap() - p[..3].iter().min().unwrap() > 80).count();
            assert!(colourful(&plain) > side * side / 12, "{side}: {}", colourful(&plain));
            let light = |px: &[u8]| px.chunks(4).map(|p| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])).sum::<u32>();
            let half = plain.len() / 2;
            assert!(light(&plain[half..]) > light(&plain[..half]));

            let (_, grey) = draw(&picture, Look { grey: true, dot: false }).unwrap();
            assert_eq!(colourful(&grey), 0);
            assert!(light(&grey) < light(&plain));
            assert!(grey.chunks(4).zip(plain.chunks(4)).all(|(a, b)| a[3] == b[3]), "the same shape");

            let (_, dot) = draw(&picture, Look { grey: true, dot: true }).unwrap();
            let c = (side as f32 * 0.75) as usize;
            assert_eq!(at(&dot, side, c, c), [AMBER[0], AMBER[1], AMBER[2], 255]);
            assert_eq!(at(&dot, side, side / 4, side / 4), at(&grey, side, side / 4, side / 4), "the rest stays");
        }
        assert_eq!(sizes, [16, 20, 24, 28, 32, 36, 40, 48, 64, 96]);
    }

    #[test]
    fn what_is_no_such_picture_gives_none() {
        let good = &pictures()[0];
        assert!(draw(&good[..good.len() / 2], Look::default()).is_none(), "cut short");
        assert!(draw(&[], Look::default()).is_none());
        let mut other = good.clone();
        other[14] = 24;
        assert!(draw(&other, Look::default()).is_none(), "24 bits");
        let mut wide = good.clone();
        wide[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(draw(&wide, Look::default()).is_none());
    }
}

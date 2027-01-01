//! A value drawn as the tray icon (Settings → System → Tray icon), like HWiNFO's
//! tray icons: from the text's coverage, drawn by Windows on a larger canvas
//! (`win/tray_value.rs`), to the icon's pixels, the inked part centred.

/// The icon's RGBA pixels (`size`×`size`, straight alpha) from the text's
/// coverage (`canvas`×`canvas`, a byte per pixel, 0 to 255): the inked part
/// centred in `rgb`, its edges cut off if it is larger than the icon.
pub fn icon_pixels(coverage: &[u8], canvas: usize, size: usize, rgb: [u8; 3]) -> Vec<u8> {
    let mut out = vec![0u8; size * size * 4];
    if coverage.len() < canvas * canvas {
        return out;
    }
    // The inked box.
    let (mut x0, mut y0, mut x1, mut y1) = (canvas, canvas, 0, 0);
    for y in 0..canvas {
        for x in 0..canvas {
            if coverage[y * canvas + x] > 0 {
                x0 = x0.min(x);
                x1 = x1.max(x + 1);
                y0 = y0.min(y);
                y1 = y1.max(y + 1);
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return out;
    }
    let shift = |lo: usize, hi: usize| (size as isize - (hi - lo) as isize) / 2 - lo as isize;
    let (dx, dy) = (shift(x0, x1), shift(y0, y1));
    for y in y0..y1 {
        for x in x0..x1 {
            let (tx, ty) = (x as isize + dx, y as isize + dy);
            if tx < 0 || ty < 0 || tx >= size as isize || ty >= size as isize {
                continue;
            }
            let i = (ty as usize * size + tx as usize) * 4;
            out[i..i + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], coverage[y * canvas + x]]);
        }
    }
    out
}

/// The scaling Windows calls 100 %, in dots per inch.
pub const PLAIN_DPI: u32 = 96;

/// The side of a tray icon in pixels: the small icon's side Windows gives for the
/// taskbar's scaling `dpi`, or 16 at 100 % scaled when it gives none.
pub fn tray_side(given: i32, dpi: u32) -> i32 {
    let scaled = i32::try_from(dpi.max(PLAIN_DPI / 2) * 16 / PLAIN_DPI).unwrap_or(64);
    (if given > 0 { given } else { scaled }).clamp(16, 64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_icon_grows_with_the_taskbars_scaling() {
        assert_eq!(tray_side(16, 96), 16);
        assert_eq!(tray_side(20, 120), 20);
        assert_eq!(tray_side(24, 144), 24);
        // Windows gave nothing: 16 pixels scaled.
        assert_eq!(tray_side(0, 120), 20);
        assert_eq!(tray_side(0, 144), 24);
        assert_eq!(tray_side(0, 0), 16);
        assert_eq!(tray_side(900, 960), 64);
    }

    #[test]
    fn the_ink_is_centred_and_coloured() {
        // A 2×2 mark near a corner of an 8×8 canvas.
        let mut coverage = vec![0u8; 64];
        for (x, y) in [(1, 1), (2, 1), (1, 2), (2, 2)] {
            coverage[y * 8 + x] = 200;
        }
        coverage[2 * 8 + 2] = 90;
        let px = icon_pixels(&coverage, 8, 4, [255, 255, 255]);
        let alpha: Vec<u8> = px.chunks(4).map(|p| p[3]).collect();
        assert_eq!(alpha, [0, 0, 0, 0, 0, 200, 200, 0, 0, 200, 90, 0, 0, 0, 0, 0]);
        assert_eq!(&px[5 * 4..5 * 4 + 3], &[255, 255, 255]);
    }

    #[test]
    fn nothing_inked_or_too_little_coverage_gives_an_empty_icon() {
        assert!(icon_pixels(&[0; 64], 8, 4, [0, 0, 0]).iter().all(|b| *b == 0));
        assert_eq!(icon_pixels(&[1; 3], 8, 4, [0, 0, 0]).len(), 64);
    }

    #[test]
    fn ink_larger_than_the_icon_is_cut_evenly() {
        // A 6-wide bar on an 8×8 canvas into a 4×4 icon: the middle four.
        let mut coverage = vec![0u8; 64];
        for (x, v) in (1..7).zip([10u8, 20, 30, 40, 50, 60]) {
            coverage[3 * 8 + x] = v;
        }
        let px = icon_pixels(&coverage, 8, 4, [0, 0, 0]);
        let row: Vec<u8> = px.chunks(4).skip(4).take(4).map(|p| p[3]).collect();
        assert_eq!(row, [20, 30, 40, 50]);
    }
}

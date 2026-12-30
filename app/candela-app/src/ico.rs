//! The largest picture of an `.ico` file when it is a PNG, as Windows keeps its
//! 256-pixel pictures: the icon of Candela's notifications. build.rs takes it
//! from `resources/candela.ico` (it includes this file).

/// The PNG of the largest picture in `ico`, if that one is a PNG.
pub fn largest_png(ico: &[u8]) -> Option<&[u8]> {
    let u16_at = |i: usize| Some(u16::from_le_bytes(ico.get(i..i + 2)?.try_into().ok()?));
    let u32_at = |i: usize| Some(u32::from_le_bytes(ico.get(i..i + 4)?.try_into().ok()?));
    // Reserved 0, type 1 (an icon), then the number of pictures.
    if u16_at(0)? != 0 || u16_at(2)? != 1 {
        return None;
    }
    let side = |b: u8| if b == 0 { 256 } else { u32::from(b) };
    let mut largest: Option<(u32, &[u8])> = None;
    for i in 0..usize::from(u16_at(4)?) {
        // Each picture: width, height (0 for 256), ..., its length and place.
        let at = 6 + 16 * i;
        let pixels = side(*ico.get(at)?) * side(*ico.get(at + 1)?);
        let len = usize::try_from(u32_at(at + 8)?).ok()?;
        let offset = usize::try_from(u32_at(at + 12)?).ok()?;
        let data = ico.get(offset..offset.checked_add(len)?)?;
        if largest.is_none_or(|(p, _)| pixels > p) {
            largest = Some((pixels, data));
        }
    }
    let (_, data) = largest?;
    data.starts_with(b"\x89PNG\r\n\x1a\n").then_some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icons_256_pixel_png_is_found() {
        let ico = include_bytes!("../resources/candela.ico");
        let png = largest_png(ico).expect("a PNG picture");
        assert!(png.starts_with(b"\x89PNG"));
        // Its header says 256 × 256.
        assert_eq!(&png[16..24], &[0, 0, 1, 0, 0, 0, 1, 0]);
    }

    #[test]
    fn other_files_have_none() {
        assert_eq!(largest_png(b""), None);
        assert_eq!(largest_png(b"\x89PNG\r\n\x1a\n"), None);
        // One 16-pixel picture, not a PNG.
        let mut bmp = vec![0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0, 4, 0, 0, 0, 22, 0, 0, 0];
        bmp.extend_from_slice(b"BMP!");
        assert_eq!(largest_png(&bmp), None);
        // A picture said to lie past the end of the file.
        let mut cut = bmp.clone();
        cut[14] = 200;
        assert_eq!(largest_png(&cut), None);
    }
}

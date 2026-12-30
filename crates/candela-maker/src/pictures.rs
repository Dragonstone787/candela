//! A package's pictures: product photos, a logo, pictures for its page. PNG or WebP only:
//! an SVG can hold scripts and addresses of other servers. Whoever shows one says what it
//! is by its first bytes, never by its name.

/// The largest file.
pub const MAX_BYTES: usize = 2 << 20;
/// Pixels along a side.
const MAX_SIDE: u32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Its media type.
    pub kind: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Whether a file's name is a picture's.
pub fn is_name(name: &str) -> bool {
    name.ends_with(".png") || name.ends_with(".webp")
}

/// What the picture `data` is, from its header.
pub fn look(data: &[u8]) -> Result<Picture, String> {
    if data.len() > MAX_BYTES {
        return Err(format!("larger than {} MB", MAX_BYTES >> 20));
    }
    let found = png(data).or_else(|| webp(data)).ok_or("not a PNG or a still WebP picture")?;
    if found.width == 0 || found.height == 0 || found.width > MAX_SIDE || found.height > MAX_SIDE {
        return Err(format!("{} x {} pixels; at most {MAX_SIDE} each way", found.width, found.height));
    }
    Ok(found)
}

fn png(data: &[u8]) -> Option<Picture> {
    let header = data.strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR")?;
    let number = |at: usize| Some(u32::from_be_bytes(header.get(at..at + 4)?.try_into().ok()?));
    Some(Picture { kind: "image/png", width: number(0)?, height: number(4)? })
}

fn webp(data: &[u8]) -> Option<Picture> {
    if data.get(..4)? != b"RIFF" || data.get(8..12)? != b"WEBP" {
        return None;
    }
    let body = data.get(20..)?;
    let b = |at: usize| body.get(at).copied().map(u32::from);
    let (width, height) = match data.get(12..16)? {
        b"VP8 " if body.get(3..6)? == [0x9d, 0x01, 0x2a] => {
            ((b(6)? | b(7)? << 8) & 0x3fff, (b(8)? | b(9)? << 8) & 0x3fff)
        }
        b"VP8L" if b(0)? == 0x2f => {
            let bits = b(1)? | b(2)? << 8 | b(3)? << 16 | b(4)? << 24;
            ((bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1)
        }
        // (Bit 1: it moves.)
        b"VP8X" if b(0)? & 2 == 0 => {
            ((b(4)? | b(5)? << 8 | b(6)? << 16) + 1, (b(7)? | b(8)? << 8 | b(9)? << 16) + 1)
        }
        _ => return None,
    };
    Some(Picture { kind: "image/webp", width, height })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The beginning of a PNG with this size.
    pub fn png(width: u32, height: u32) -> Vec<u8> {
        [&b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"[..], &width.to_be_bytes(), &height.to_be_bytes(), &[8, 6, 0, 0, 0]].concat()
    }

    #[test]
    fn pictures_are_known_by_their_first_bytes() {
        let p = look(&png(640, 480)).unwrap();
        assert_eq!((p.kind, p.width, p.height), ("image/png", 640, 480));
        assert!(look(&png(0, 5)).is_err());
        assert!(look(&png(9000, 5)).unwrap_err().contains("4096"));
        let riff = |kind: &[u8], body: &[u8]| [b"RIFF\0\0\0\0WEBP", kind, &[0; 4], body].concat();
        let p = look(&riff(b"VP8X", &[0, 0, 0, 0, 0x7f, 2, 0, 0xdf, 1, 0])).unwrap();
        assert_eq!((p.kind, p.width, p.height), ("image/webp", 640, 480));
        assert!(look(&riff(b"VP8X", &[2, 0, 0, 0, 0x7f, 2, 0, 0xdf, 1, 0])).is_err(), "one that moves");
        let p = look(&riff(b"VP8 ", &[0, 0, 0, 0x9d, 1, 0x2a, 0x80, 2, 0xe0, 1])).unwrap();
        assert_eq!((p.width, p.height), (640, 480));
        // 639 | 479 << 14
        let p = look(&riff(b"VP8L", &[0x2f, 0x7f, 0xc2, 0x77, 0])).unwrap();
        assert_eq!((p.width, p.height), (640, 480));
        for bad in [&b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"[..], b"GIF89a", b"", b"RIFF"] {
            assert!(look(bad).is_err());
        }
    }
}

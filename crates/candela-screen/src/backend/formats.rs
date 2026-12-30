//! The pixel formats a Windows capture may deliver and how their pixels decode.
//! DXGI's `DXGI_FORMAT` and Windows.Graphics.Capture's `DirectXPixelFormat` use
//! the same numbers.

// Used by the Windows backends (and the tests) only.
#![cfg_attr(not(windows), allow(dead_code))]

use crate::pipeline::RawPixels;

/// `DXGI_FORMAT` values (dxgiformat.h).
pub(crate) const R16G16B16A16_FLOAT: i32 = 10;
pub(crate) const R10G10B10A2_UNORM: i32 = 24;
pub(crate) const R8G8B8A8_UNORM: i32 = 28;
pub(crate) const R8G8B8A8_UNORM_SRGB: i32 = 29;
pub(crate) const B8G8R8A8_UNORM: i32 = 87;
pub(crate) const B8G8R8A8_UNORM_SRGB: i32 = 91;

/// The formats desktop duplication asks for, most wanted first.
/// `DuplicateOutput1` hands a fullscreen program's own back buffer over when its
/// format is listed, and converts it into a listed one when it isn't; B8G8R8A8 is
/// the desktop's usual format and must be listed.
///
/// HDR monitors want FP16 scRGB first, as before. They leave R10G10B10A2 out: on
/// an HDR monitor a 10-bit buffer holds either sRGB or HDR10 (PQ), and the
/// picture doesn't say which, so Windows converts it instead. On an SDR monitor
/// it can only be sRGB.
pub(crate) fn duplication_formats(hdr: bool) -> &'static [i32] {
    if hdr {
        &[
            R16G16B16A16_FLOAT,
            B8G8R8A8_UNORM,
            B8G8R8A8_UNORM_SRGB,
            R8G8B8A8_UNORM,
            R8G8B8A8_UNORM_SRGB,
        ]
    } else {
        &[
            B8G8R8A8_UNORM,
            B8G8R8A8_UNORM_SRGB,
            R8G8B8A8_UNORM,
            R8G8B8A8_UNORM_SRGB,
            R10G10B10A2_UNORM,
            R16G16B16A16_FLOAT,
        ]
    }
}

/// A format's name for the log (`B8G8R8A8_UNORM`), or its number.
pub(crate) fn name(format: i32) -> String {
    match format {
        R16G16B16A16_FLOAT => "R16G16B16A16_FLOAT".into(),
        R10G10B10A2_UNORM => "R10G10B10A2_UNORM".into(),
        R8G8B8A8_UNORM => "R8G8B8A8_UNORM".into(),
        R8G8B8A8_UNORM_SRGB => "R8G8B8A8_UNORM_SRGB".into(),
        B8G8R8A8_UNORM => "B8G8R8A8_UNORM".into(),
        B8G8R8A8_UNORM_SRGB => "B8G8R8A8_UNORM_SRGB".into(),
        other => format!("DXGI format {other}"),
    }
}

/// How a captured image's pixels are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    /// 8-bit BGRA, sRGB-encoded: the desktop's usual format.
    Bgra8,
    /// 8-bit RGBA, sRGB-encoded.
    Rgba8,
    /// 10-bit RGB and 2-bit alpha in one little-endian word, red in the low
    /// bits; sRGB-encoded, as on an SDR monitor.
    Rgb10a2,
    /// Half-float RGBA, linear scRGB (HDR desktops).
    Rgba16f,
}

impl Layout {
    /// The layout of `format`, `None` for a format this code can't decode.
    pub(crate) fn of(format: i32) -> Option<Self> {
        match format {
            B8G8R8A8_UNORM | B8G8R8A8_UNORM_SRGB => Some(Self::Bgra8),
            R8G8B8A8_UNORM | R8G8B8A8_UNORM_SRGB => Some(Self::Rgba8),
            R10G10B10A2_UNORM => Some(Self::Rgb10a2),
            R16G16B16A16_FLOAT => Some(Self::Rgba16f),
            _ => None,
        }
    }

    pub(crate) fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgba16f => 8,
            Self::Bgra8 | Self::Rgba8 | Self::Rgb10a2 => 4,
        }
    }

    /// Tightly packed rows of pixels in this layout as a picture for the
    /// pipeline (8-bit RGBA turns into BGRA; nothing is lost).
    pub(crate) fn pixels(self, mut bytes: Vec<u8>) -> RawPixels {
        match self {
            Self::Bgra8 => RawPixels::Bgra8(bytes),
            Self::Rgba8 => {
                for p in bytes.chunks_exact_mut(4) {
                    p.swap(0, 2);
                }
                RawPixels::Bgra8(bytes)
            }
            Self::Rgb10a2 => RawPixels::Rgb10a2(
                bytes
                    .chunks_exact(4)
                    .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                    .collect(),
            ),
            Self::Rgba16f => RawPixels::Rgba16f(
                bytes
                    .chunks_exact(2)
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))
                    .collect(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_have_their_channel_layouts() {
        assert_eq!(Layout::of(B8G8R8A8_UNORM), Some(Layout::Bgra8));
        assert_eq!(Layout::of(B8G8R8A8_UNORM_SRGB), Some(Layout::Bgra8));
        assert_eq!(Layout::of(R8G8B8A8_UNORM), Some(Layout::Rgba8));
        assert_eq!(Layout::of(R8G8B8A8_UNORM_SRGB), Some(Layout::Rgba8));
        assert_eq!(Layout::of(R10G10B10A2_UNORM), Some(Layout::Rgb10a2));
        assert_eq!(Layout::of(R16G16B16A16_FLOAT), Some(Layout::Rgba16f));
        // R10G10B10_XR_BIAS_A2_UNORM and an unknown number.
        assert_eq!(Layout::of(89), None);
        assert_eq!(Layout::of(0), None);
        assert_eq!(Layout::Rgba16f.bytes_per_pixel(), 8);
        assert_eq!(Layout::Rgb10a2.bytes_per_pixel(), 4);
        assert_eq!(name(R10G10B10A2_UNORM), "R10G10B10A2_UNORM");
        assert_eq!(name(89), "DXGI format 89");
    }

    #[test]
    fn duplication_asks_for_what_it_can_decode() {
        for hdr in [false, true] {
            let list = duplication_formats(hdr);
            assert!(list.iter().all(|&f| Layout::of(f).is_some()), "{list:?}");
            assert!(list.contains(&B8G8R8A8_UNORM), "the desktop's own format");
            let mut unique = list.to_vec();
            unique.sort_unstable();
            unique.dedup();
            assert_eq!(unique.len(), list.len());
        }
        assert_eq!(duplication_formats(true)[..2], [R16G16B16A16_FLOAT, B8G8R8A8_UNORM]);
        assert_eq!(duplication_formats(false)[0], B8G8R8A8_UNORM);
        assert_eq!(duplication_formats(false).len(), 6);
        assert!(!duplication_formats(true).contains(&R10G10B10A2_UNORM), "PQ or sRGB: unknown");
    }

    #[test]
    fn pixels_decode_by_layout() {
        // One orange pixel (r 255, g 128, b 0) in each 8-bit order.
        let bgra = Layout::Bgra8.pixels(vec![0, 128, 255, 255]);
        assert_eq!(bgra, RawPixels::Bgra8(vec![0, 128, 255, 255]));
        assert_eq!(Layout::Rgba8.pixels(vec![255, 128, 0, 255]), bgra);
        // 10 bits each: red 1023, green 512, blue 0, alpha 3.
        let word: u32 = 1023 | (512 << 10) | (3 << 30);
        assert_eq!(
            Layout::Rgb10a2.pixels(word.to_le_bytes().to_vec()),
            RawPixels::Rgb10a2(vec![word])
        );
        // Half floats 1.0 (0x3c00) and 0.5 (0x3800), little-endian.
        assert_eq!(
            Layout::Rgba16f.pixels(vec![0x00, 0x3c, 0x00, 0x38, 0, 0, 0x00, 0x3c]),
            RawPixels::Rgba16f(vec![0x3c00, 0x3800, 0, 0x3c00])
        );
    }

    #[cfg(windows)]
    #[test]
    fn numbers_match_the_windows_headers() {
        use windows::Win32::Graphics::Dxgi::Common::*;
        for (ours, theirs) in [
            (R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT),
            (R10G10B10A2_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM),
            (R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM),
            (R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB),
            (B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM),
            (B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB),
        ] {
            assert_eq!(ours, theirs.0);
        }
    }
}

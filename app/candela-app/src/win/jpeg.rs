//! A dashboard window's pictures, decoded by Windows' own JPEG decoder (WIC, a part of
//! every Windows) into plain memory, scaled to the window on the way.

use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGR, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapInterpolationModeLinear,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::Interface;

/// The longest side a picture or window may have (a picture's is 7680 at most).
const MAX_SIDE: u32 = 16_384;

/// For one thread, which has COM.
pub struct Decoder(IWICImagingFactory);

impl Decoder {
    pub fn new() -> Result<Self, String> {
        // SAFETY: a plain COM call; the thread that has COM keeps the object.
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
            .map(Self)
            .map_err(|e| format!("no picture decoder: {}", e.message()))
    }

    /// Decodes `jpeg` into `out`, 4 bytes a pixel (blue, green, red, unused) from the top
    /// row down, at the size `fit` says for the picture's own. Returns that size.
    pub fn decode(
        &self,
        jpeg: &[u8],
        fit: impl FnOnce((u32, u32)) -> (u32, u32),
        out: &mut Vec<u8>,
    ) -> Result<(u32, u32), String> {
        let failed = |e: windows::core::Error| e.message();
        // SAFETY: COM calls on this thread's own objects. The stream reads `jpeg`, which
        // outlives every object made here; `CopyPixels` is told how long `out` is.
        unsafe {
            let stream = self.0.CreateStream().map_err(failed)?;
            stream.InitializeFromMemory(jpeg).map_err(failed)?;
            let decoder = self
                .0
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
                .map_err(failed)?;
            let mut picture: IWICBitmapSource = decoder.GetFrame(0).and_then(|f| f.cast()).map_err(failed)?;
            let mut own = (0, 0);
            picture.GetSize(&mut own.0, &mut own.1).map_err(failed)?;
            let size = fit(own);
            for side in [own.0, own.1, size.0, size.1] {
                if !(1..=MAX_SIDE).contains(&side) {
                    return Err(format!("{} × {} pixels, shown at {} × {}", own.0, own.1, size.0, size.1));
                }
            }
            if size != own {
                // Smaller: every pixel counts, or thin lines and text get gaps.
                let smaller = size.0 < own.0 || size.1 < own.1;
                let mode = if smaller { WICBitmapInterpolationModeFant } else { WICBitmapInterpolationModeLinear };
                let scaler = self.0.CreateBitmapScaler().map_err(failed)?;
                scaler.Initialize(&picture, size.0, size.1, mode).map_err(failed)?;
                picture = scaler.cast().map_err(failed)?;
            }
            let pixels = self.0.CreateFormatConverter().map_err(failed)?;
            pixels
                .Initialize(
                    &picture,
                    &GUID_WICPixelFormat32bppBGR,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .map_err(failed)?;
            let row = size.0 * 4;
            out.resize(row as usize * size.1 as usize, 0);
            pixels.CopyPixels(std::ptr::null(), row, out).map_err(failed)?;
            Ok(size)
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::win::sys::Com;

    /// 32 × 16 pixels, the left half red and the right half blue.
    pub const RED_AND_BLUE: &[u8] = include_bytes!("../../resources/test-picture.jpg");

    fn near(pixel: &[u8], bgr: [u8; 3]) -> bool {
        pixel.iter().zip(bgr).all(|(a, b)| a.abs_diff(b) < 24)
    }

    #[test]
    fn a_picture_is_decoded_at_the_size_asked_for() {
        let _com = Com::init();
        let decoder = Decoder::new().unwrap();
        let mut out = Vec::new();
        for (w, h) in [(32, 16), (64, 32), (16, 8), (32, 16)] {
            let size = decoder.decode(RED_AND_BLUE, |own| {
                assert_eq!(own, (32, 16));
                (w, h)
            }, &mut out);
            assert_eq!(size, Ok((w, h)));
            assert_eq!(out.len(), (w * h * 4) as usize);
            for y in 0..h {
                let row = &out[(y * w * 4) as usize..][..(w * 4) as usize];
                assert!(near(&row[..3], [0, 0, 255]) && near(&row[row.len() - 4..][..3], [255, 0, 0]), "{w} × {h}: {row:?}");
            }
        }
    }

    #[test]
    fn what_is_no_picture_is_an_error() {
        let _com = Com::init();
        let decoder = Decoder::new().unwrap();
        let mut out = Vec::new();
        assert!(decoder.decode(b"", |own| own, &mut out).is_err());
        assert!(decoder.decode(b"{\"error\": \"no\"}", |own| own, &mut out).is_err());
        assert!(decoder.decode(&RED_AND_BLUE[..100], |own| own, &mut out).is_err());
        assert!(decoder.decode(RED_AND_BLUE, |_| (0, 16), &mut out).is_err());
    }
}

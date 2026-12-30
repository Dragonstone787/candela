//! Measures the window's texts with Windows itself, in the font the window has
//! ([`Ruler`]). A dialog unit is not a round number of pixels, so how much text fits
//! a box differs a little from one scaling to the next: each text is measured at all
//! the usual ones, and the largest counts, since the window can be moved to another
//! screen.

use crate::layout::{FACE, Font, HEADING, HEADING_WEIGHT, POINTS, Ruler};
use windows::Win32::Foundation::{RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CreateCompatibleDC, CreateFontW, DEFAULT_CHARSET, DT_CALCRECT, DT_EXPANDTABS, DT_NOPREFIX,
    DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW, GetTextExtentPoint32W, GetTextMetricsW, HDC, HFONT, HGDIOBJ,
    SelectObject, TEXTMETRICW,
};
use windows::core::HSTRING;

/// Pixels per inch at 100, 125, 150, 175, 200, 250 and 300 %.
pub const DPIS: [i32; 7] = [96, 120, 144, 168, 192, 240, 288];

/// The two fonts at one scaling, and the pixels of a dialog unit there.
struct Fonts {
    text: HFONT,
    heading: HFONT,
    /// Four dialog units across and eight down are this many pixels.
    base: (i32, i32),
}

pub struct Gdi {
    dc: HDC,
    fonts: Vec<Fonts>,
}

impl Gdi {
    pub fn new() -> Self {
        Self::at(&DPIS)
    }

    /// Only at these scalings.
    pub fn at(dpis: &[i32]) -> Self {
        // SAFETY: a memory DC to measure in, freed with the fonts when this is dropped.
        let dc = unsafe { CreateCompatibleDC(None) };
        let mut gdi = Self { dc, fonts: Vec::new() };
        for dpi in dpis {
            let height = -((i32::from(POINTS) * dpi + 36) / 72);
            let text = font(height, 400);
            let heading = font(height * HEADING.0 / HEADING.1, HEADING_WEIGHT);
            gdi.fonts.push(Fonts { text, heading, base: gdi.base(text) });
        }
        gdi
    }

    fn select(&self, font: HFONT) {
        // SAFETY: a font and a DC made here; the DC's first font isn't needed again.
        unsafe {
            SelectObject(self.dc, HGDIOBJ(font.0));
        }
    }

    /// The size of `text` on one line, in pixels.
    fn extent(&self, text: &str) -> SIZE {
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE::default();
        // SAFETY: the slice and the result outlive the call.
        unsafe {
            let _ = GetTextExtentPoint32W(self.dc, &text, &mut size);
        }
        size
    }

    /// The pixels of 4 × 8 dialog units with `font`, the way a dialog works them out.
    fn base(&self, font: HFONT) -> (i32, i32) {
        self.select(font);
        let letters: String = ('A'..='Z').chain('a'..='z').collect();
        let mut metrics = TEXTMETRICW::default();
        // SAFETY: the result outlives the call.
        unsafe {
            let _ = GetTextMetricsW(self.dc, &mut metrics);
        }
        ((self.extent(&letters).cx / 26 + 1) / 2, metrics.tmHeight)
    }

    /// The largest `measure` finds, over every scaling that has its fonts.
    fn largest(&self, font: Font, measure: impl Fn((i32, i32)) -> i32) -> i16 {
        let mut most = 0;
        for fonts in self.fonts.iter().filter(|f| f.base.0 > 0 && f.base.1 > 0) {
            self.select(match font {
                Font::Text => fonts.text,
                Font::Heading => fonts.heading,
            });
            most = most.max(measure(fonts.base));
        }
        i16::try_from(most).unwrap_or(i16::MAX)
    }
}

impl Ruler for Gdi {
    fn width(&self, text: &str, font: Font) -> i16 {
        self.largest(font, |(x, _)| (self.extent(text).cx * 4 + x - 1) / x)
    }

    fn lines(&self, text: &str, font: Font, width: i16) -> i16 {
        if text.is_empty() {
            return 0;
        }
        self.largest(font, |(x, _)| {
            let size = wrapped(self.dc, text, i32::from(width) * x / 4);
            let line = self.extent("X").cy.max(1);
            (size.cy + line - 1) / line
        })
    }
}

impl Drop for Gdi {
    fn drop(&mut self) {
        // SAFETY: the DC and the fonts made in `new`; the DC goes first, as it holds one.
        unsafe {
            let _ = DeleteDC(self.dc);
            for fonts in &self.fonts {
                let _ = DeleteObject(HGDIOBJ(fonts.text.0));
                let _ = DeleteObject(HGDIOBJ(fonts.heading.0));
            }
        }
    }
}

/// How large `text` is in `dc`'s font when it is wrapped to `width` pixels, as a
/// static control draws it. A word longer than that makes it wider.
pub fn wrapped(dc: HDC, text: &str, width: i32) -> SIZE {
    let mut text: Vec<u16> = text.encode_utf16().collect();
    let mut rect = RECT { left: 0, top: 0, right: width, bottom: 0 };
    // SAFETY: the buffer and the rectangle outlive the call, which only measures.
    unsafe {
        DrawTextW(dc, &mut text, &mut rect, DT_CALCRECT | DT_WORDBREAK | DT_EXPANDTABS | DT_NOPREFIX);
    }
    SIZE { cx: rect.right, cy: rect.bottom }
}

fn font(height: i32, weight: i32) -> HFONT {
    // SAFETY: plain values and a name that outlives the call.
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            Default::default(),
            Default::default(),
            CLEARTYPE_QUALITY,
            0,
            &HSTRING::from(FACE),
        )
    }
}

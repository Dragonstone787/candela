//! Where things go in a dashboard window, and whether other windows hide it, apart
//! from Windows itself. (The window: `win/dashboard.rs`.)

/// A rectangle in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn holds(&self, other: &Rect) -> bool {
        self.x <= other.x
            && self.y <= other.y
            && self.x + self.w >= other.x + other.w
            && self.y + self.h >= other.y + other.h
    }
}

/// Where a picture goes in a window: whole, as large as it fits and in the middle.
/// Where only a sliver of the window would stay black (the service rounds the size it
/// draws at for a large monitor), the picture fills it.
pub fn fit(picture: (u32, u32), window: (u32, u32)) -> Rect {
    let (pw, ph) = (f64::from(picture.0.max(1)), f64::from(picture.1.max(1)));
    let (w, h) = (f64::from(window.0), f64::from(window.1));
    let k = (w / pw).min(h / ph);
    let side = |picture: f64, window: f64| {
        let side = (picture * k).round().clamp(1.0, window.max(1.0));
        if window - side <= window / 200.0 { window.max(1.0) } else { side }
    };
    let (fw, fh) = (side(pw, w), side(ph, h));
    Rect { x: ((w - fw) / 2.0) as i32, y: ((h - fh) / 2.0) as i32, w: fw as i32, h: fh as i32 }
}

/// What a picture at `at` leaves of a window: above, below, left and right of it.
pub fn around(at: Rect, window: (i32, i32)) -> [Rect; 4] {
    let (w, h) = window;
    let (right, bottom) = (at.x + at.w, at.y + at.h);
    [
        Rect { x: 0, y: 0, w, h: at.y },
        Rect { x: 0, y: bottom, w, h: h - bottom },
        Rect { x: 0, y: at.y, w: at.x, h: at.h },
        Rect { x: right, y: at.y, w: w - right, h: at.h },
    ]
}

/// A window's message: its box, and the space around the text in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteBox {
    pub place: Rect,
    pub pad: (i32, i32),
}

/// A length of the website's style sheet (`.sw-note`) at the monitor's scale.
pub fn scaled(length: i32, dpi: u32) -> i32 {
    (f64::from(length) * f64::from(dpi) / 96.0).round() as i32
}

const PAD: (i32, i32) = (14, 8);

/// The widest a message's text may be in a window `width` pixels wide.
pub fn note_width(width: i32, dpi: u32) -> i32 {
    ((width * 9 / 10).min(scaled(560, dpi)) - 2 * scaled(PAD.0, dpi)).max(1)
}

/// Where a message with a text of that size goes: over a picture at the bottom, above the
/// `taskbar` pixels that Windows' own bar takes there, else in the middle.
pub fn note_box(window: (i32, i32), text: (i32, i32), dpi: u32, over_picture: bool, taskbar: i32) -> NoteBox {
    let pad = (scaled(PAD.0, dpi), scaled(PAD.1, dpi));
    let (w, h) = (text.0 + 2 * pad.0, text.1 + 2 * pad.1);
    let middle = (window.1 - h) / 2;
    let y = if over_picture { (window.1 - taskbar - h - scaled(24, dpi)).max(middle) } else { middle };
    NoteBox { place: Rect { x: (window.0 - w) / 2, y, w, h }, pad }
}

/// Another window, in front of a dashboard window.
#[derive(Clone, Copy, Debug, Default)]
pub struct Front {
    pub place: Rect,
    /// On the desktop at all: neither hidden, minimised nor on another virtual desktop.
    pub there: bool,
    /// Something of what is under it may show, or clicks go through it: a layered,
    /// click-through or cut-out window, or one drawn without Windows knowing its pixels.
    pub see_through: bool,
    /// A helper that is never the window in use (an overlay, the taskbar).
    pub helper: bool,
    pub topmost: bool,
    /// The window in use.
    pub active: bool,
}

/// Whether the window in front hides all of a dashboard window at `under`. When in
/// doubt it doesn't: overlays lie over whole monitors and show nothing, and a
/// dashboard that stands still is worse than one drawn for nobody.
pub fn hides(front: &Front, under: &Rect) -> bool {
    front.there
        && !front.see_through
        && !front.helper
        // (A game is top-most now and then, but also in use.)
        && (!front.topmost || front.active)
        && front.place.holds(under)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn a_picture_is_shown_whole_and_in_its_own_shape() {
        assert_eq!(fit((1920, 480), (1920, 480)), rect(0, 0, 1920, 480));
        // A window on a monitor of another shape: black above and below, or beside.
        assert_eq!(fit((1920, 480), (1920, 1080)), rect(0, 300, 1920, 480));
        assert_eq!(fit((480, 1920), (1920, 1080)), rect(825, 0, 270, 1080));
        assert_eq!(fit((1920, 480), (960, 540)), rect(0, 150, 960, 240));
        // A 4K monitor gets a smaller picture, whose shape is off by a rounded pixel.
        assert_eq!(fit((2698, 1517), (3840, 2160)), rect(0, 0, 3840, 2160));
        assert_eq!(fit((7680, 64), (100, 100)), rect(0, 49, 100, 1));
        // Nothing to divide by.
        assert_eq!(fit((0, 0), (100, 50)), rect(25, 0, 50, 50));
        assert_eq!(fit((100, 50), (0, 0)), rect(0, 0, 1, 1));
    }

    #[test]
    fn the_rest_of_the_window_is_black() {
        let covered = |at: Rect, window: (i32, i32)| -> i32 {
            around(at, window).iter().filter(|r| r.w > 0 && r.h > 0).map(|r| r.w * r.h).sum::<i32>() + at.w * at.h
        };
        for at in [rect(0, 0, 1920, 480), rect(0, 300, 1920, 480), rect(825, 0, 270, 1080), Rect::default()] {
            assert_eq!(covered(at, (1920, 1080)), 1920 * 1080, "{at:?}");
        }
        assert_eq!(around(rect(825, 0, 270, 1080), (1920, 1080))[2..], [rect(0, 0, 825, 1080), rect(1095, 0, 825, 1080)]);
    }

    #[test]
    fn a_message_lies_over_a_picture_or_in_the_middle() {
        let over = note_box((1920, 480), (200, 20), 96, true, 0);
        assert_eq!((over.place, over.pad), (rect(846, 420, 228, 36), (14, 8)));
        assert_eq!(note_box((1920, 480), (200, 20), 96, false, 0).place, rect(846, 222, 228, 36));
        // At 150 %.
        assert_eq!(note_box((3840, 2160), (300, 30), 144, true, 0).place, rect(1749, 2070, 342, 54));
        // A panel too low for the space under it: as much in the middle as it can be.
        assert_eq!(note_box((800, 64), (200, 40), 96, true, 0).place, rect(286, 4, 228, 56));
        // The taskbar lies over the window while another program is in use.
        assert_eq!(note_box((1920, 480), (200, 20), 96, true, 48).place, rect(846, 372, 228, 36));
        assert_eq!(note_box((1920, 480), (200, 20), 96, false, 48).place, rect(846, 222, 228, 36));
        assert_eq!(note_width(1920, 96), 532);
        assert_eq!(note_width(480, 96), 404);
        assert_eq!(note_width(10, 96), 1);
    }

    #[test]
    fn only_a_window_that_surely_hides_it_counts() {
        let panel = rect(2560, 0, 1920, 480);
        let game = Front { place: panel, there: true, ..Front::default() };
        assert!(hides(&game, &panel));
        assert!(hides(&Front { place: rect(2552, -8, 1936, 496), ..game }, &panel), "with borders beyond the monitor");
        assert!(!hides(&Front { place: rect(2560, 0, 1920, 440), ..game }, &panel), "the taskbar's strip is left");
        assert!(!hides(&Front { place: rect(0, 0, 2560, 1440), ..game }, &panel), "on another monitor");
        assert!(!hides(&Front { there: false, ..game }, &panel));
        assert!(!hides(&Front { see_through: true, ..game }, &panel));
        assert!(!hides(&Front { helper: true, ..game }, &panel));
        // An overlay that says nothing of itself is still on top without being in use.
        assert!(!hides(&Front { topmost: true, ..game }, &panel));
        assert!(hides(&Front { topmost: true, active: true, ..game }, &panel));
    }
}

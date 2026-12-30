//! Where the OSD goes: one of nine points of a monitor (a corner, the middle of
//! an edge, or the centre), some distance from it.

use serde::{Deserialize, Serialize};

/// The point of the monitor a layer is placed by: a corner, the middle of an
/// edge, or the centre. The JSON names of the corners are the ones the single
/// OSD of earlier versions stored (`top_left`, ...).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    #[default]
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

/// Where an anchor sits along one axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Start,
    Middle,
    End,
}

impl Anchor {
    fn sides(self) -> (Side, Side) {
        use Side::{End, Middle, Start};
        match self {
            Anchor::TopLeft => (Start, Start),
            Anchor::Top => (Middle, Start),
            Anchor::TopRight => (End, Start),
            Anchor::Left => (Start, Middle),
            Anchor::Center => (Middle, Middle),
            Anchor::Right => (End, Middle),
            Anchor::BottomLeft => (Start, End),
            Anchor::Bottom => (Middle, End),
            Anchor::BottomRight => (End, End),
        }
    }
}

/// Which monitor the OSD is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MonitorChoice {
    /// The one showing the window in front (the game), wherever it is.
    Foreground,
    /// The primary monitor.
    Primary,
    /// A monitor by its lasting id, or its number (`\\.\DISPLAY2`); the primary one
    /// while it isn't connected.
    Device(String),
}

impl MonitorChoice {
    /// `"foreground"`, `"primary"`, or a monitor's id.
    pub fn parse(text: &str) -> Self {
        match text.trim() {
            "" | "foreground" => Self::Foreground,
            "primary" => Self::Primary,
            name => Self::Device(name.to_string()),
        }
    }
}

/// A monitor's rectangle on the desktop, in physical pixels (right and bottom
/// exclusive).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// The top-left corner of a window of `size` placed by `anchor` on `monitor`,
/// `offset` away from it (pixels at 100 % display scaling, so times
/// `dpi_scale`). From a corner or an edge the offset goes inwards; along an axis
/// where the anchor is in the middle it moves right or down (negative: left or
/// up). The window is kept on the monitor where it fits.
pub fn position(
    monitor: Bounds,
    size: (u32, u32),
    anchor: Anchor,
    offset: [i32; 2],
    dpi_scale: f32,
) -> (i32, i32) {
    let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
        dpi_scale
    } else {
        1.0
    };
    let dx = (offset[0] as f32 * scale).round() as i32;
    let dy = (offset[1] as f32 * scale).round() as i32;
    let (w, h) = (
        size.0.min(i32::MAX as u32) as i32,
        size.1.min(i32::MAX as u32) as i32,
    );
    let along = |side: Side, lo: i32, hi: i32, len: i32, d: i32| match side {
        Side::Start => lo.saturating_add(d),
        Side::End => hi.saturating_sub(len).saturating_sub(d),
        Side::Middle => {
            let free = (i64::from(hi) - i64::from(lo) - i64::from(len)) / 2;
            let mid = (i64::from(lo) + free).clamp(i64::from(i32::MIN), i64::from(i32::MAX));
            (mid as i32).saturating_add(d)
        }
    };
    let (sx, sy) = anchor.sides();
    let x = along(sx, monitor.left, monitor.right, w, dx);
    let y = along(sy, monitor.top, monitor.bottom, h, dy);
    let keep = |v: i32, lo: i32, hi: i32| if hi >= lo { v.clamp(lo, hi) } else { lo };
    (
        keep(x, monitor.left, monitor.right.saturating_sub(w)),
        keep(y, monitor.top, monitor.bottom.saturating_sub(h)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const FHD: Bounds = Bounds {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    #[test]
    fn each_corner_with_its_offset() {
        let size = (200, 100);
        assert_eq!(
            position(FHD, size, Anchor::TopLeft, [16, 16], 1.0),
            (16, 16)
        );
        assert_eq!(
            position(FHD, size, Anchor::TopRight, [16, 16], 1.0),
            (1920 - 200 - 16, 16)
        );
        assert_eq!(
            position(FHD, size, Anchor::BottomLeft, [16, 16], 1.0),
            (16, 1080 - 100 - 16)
        );
        assert_eq!(
            position(FHD, size, Anchor::BottomRight, [10, 20], 1.0),
            (1710, 960)
        );
    }

    #[test]
    fn offsets_follow_display_scaling_and_other_monitors() {
        // A 4K monitor at 150 % to the right of the primary one.
        let right = Bounds {
            left: 1920,
            top: -200,
            right: 1920 + 3840,
            bottom: -200 + 2160,
        };
        assert_eq!(
            position(right, (300, 150), Anchor::TopLeft, [16, 16], 1.5),
            (1944, -176)
        );
        assert_eq!(
            position(right, (300, 150), Anchor::BottomRight, [16, 16], 1.5),
            (5760 - 300 - 24, 1960 - 150 - 24)
        );
    }

    #[test]
    fn the_window_stays_on_the_monitor() {
        assert_eq!(
            position(FHD, (200, 100), Anchor::TopLeft, [5000, -50], 1.0),
            (1720, 0)
        );
        assert_eq!(
            position(FHD, (200, 100), Anchor::BottomRight, [-30, 5000], 1.0),
            (1720, 0)
        );
        // Larger than the monitor: its top-left corner stays visible.
        assert_eq!(
            position(FHD, (4000, 3000), Anchor::BottomRight, [0, 0], 1.0),
            (0, 0)
        );
        assert_eq!(
            position(FHD, (200, 100), Anchor::TopLeft, [16, 16], f32::NAN),
            (16, 16)
        );
    }

    #[test]
    fn monitor_choices() {
        assert_eq!(
            MonitorChoice::parse("foreground"),
            MonitorChoice::Foreground
        );
        assert_eq!(MonitorChoice::parse(""), MonitorChoice::Foreground);
        assert_eq!(MonitorChoice::parse(" primary "), MonitorChoice::Primary);
        assert_eq!(
            MonitorChoice::parse(r"\\.\DISPLAY2"),
            MonitorChoice::Device(r"\\.\DISPLAY2".into())
        );
    }

    #[test]
    fn edges_and_the_centre() {
        let size = (200, 100);
        assert_eq!(position(FHD, size, Anchor::Top, [0, 16], 1.0), (860, 16));
        assert_eq!(
            position(FHD, size, Anchor::Top, [-60, 16], 1.0),
            (800, 16),
            "a negative offset moves left from the middle"
        );
        assert_eq!(position(FHD, size, Anchor::Center, [0, 0], 1.0), (860, 490));
        assert_eq!(position(FHD, size, Anchor::Left, [10, 0], 1.0), (10, 490));
        assert_eq!(position(FHD, size, Anchor::Right, [10, 20], 1.0), (1710, 510));
        assert_eq!(position(FHD, size, Anchor::Bottom, [0, 40], 1.0), (860, 940));
        // Still kept on the monitor.
        assert_eq!(position(FHD, size, Anchor::Center, [-5000, 5000], 1.0), (0, 980));
    }

    #[test]
    fn corners_are_snake_case_in_json() {
        assert_eq!(
            serde_json::to_string(&Anchor::BottomRight).unwrap(),
            "\"bottom_right\""
        );
        let c: Anchor = serde_json::from_str("\"top_right\"").unwrap();
        assert_eq!(c, Anchor::TopRight);
        assert!(serde_json::from_str::<Anchor>("\"middle\"").is_err());
    }
}

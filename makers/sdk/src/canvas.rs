use crate::Rgb;
use crate::describe::colour;
use crate::json::{Json, list, number};

/// A colour of the theme, so that a drawing fits the light and the dark look, or one of
/// your own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    Text,
    /// Text that matters less.
    Dim,
    /// Thin lines, such as a grid.
    Line,
    /// Behind something.
    Panel,
    /// The colour the user picked for Candela.
    Accent,
    Good,
    Warn,
    Bad,
    Own(Rgb),
}

impl Paint {
    fn json(self) -> String {
        match self {
            Paint::Text => r#""text""#.into(),
            Paint::Dim => r#""dim""#.into(),
            Paint::Line => r#""line""#.into(),
            Paint::Panel => r#""panel""#.into(),
            Paint::Accent => r#""accent""#.into(),
            Paint::Good => r#""good""#.into(),
            Paint::Warn => r#""warn""#.into(),
            Paint::Bad => r#""bad""#.into(),
            Paint::Own(c) => colour(c),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// What a drawing area shows: simple shapes in the area's own units, drawn one over the
/// other. It is empty each time Candela asks.
#[derive(Clone, Debug)]
pub struct Canvas {
    shapes: Json,
}

impl Default for Canvas {
    fn default() -> Self {
        Self { shapes: Json::list() }
    }
}

fn numbers(all: &[f32]) -> String {
    // A tenth of a unit is fine enough, and short.
    list(all.iter().map(|v| number(f64::from((v * 10.0).round()) / 10.0)))
}

impl Canvas {
    pub fn new() -> Self {
        Self::default()
    }

    fn shape(&mut self, is: &str, more: impl FnOnce(&mut Json)) -> &mut Self {
        let mut o = Json::object();
        o.text("is", is);
        more(&mut o);
        self.shapes.item(&o.end());
        self
    }

    /// A filled rectangle (left, top, width, height) with round corners, `round` 0 for sharp
    /// ones.
    pub fn rect(&mut self, at: [f32; 4], round: f32, fill: Paint) -> &mut Self {
        self.shape("rect", |o| {
            o.raw("at", &numbers(&at)).number("round", round.into()).raw("fill", &fill.json());
        })
    }

    /// The outline of a rectangle.
    pub fn frame(&mut self, at: [f32; 4], round: f32, line: Paint, thick: f32) -> &mut Self {
        self.shape("rect", |o| {
            o.raw("at", &numbers(&at)).number("round", round.into());
            o.raw("line", &line.json()).number("width", thick.into());
        })
    }

    /// A filled circle (middle and radius).
    pub fn disc(&mut self, at: [f32; 3], fill: Paint) -> &mut Self {
        self.shape("circle", |o| {
            o.raw("at", &numbers(&at)).raw("fill", &fill.json());
        })
    }

    /// A part of a circle's line (middle and radius), from and to in degrees, 0 at the top,
    /// clockwise.
    pub fn arc(&mut self, at: [f32; 3], from: f32, to: f32, line: Paint, thick: f32) -> &mut Self {
        self.shape("arc", |o| {
            o.raw("at", &numbers(&at)).number("from", from.into()).number("to", to.into());
            o.raw("line", &line.json()).number("width", thick.into());
        })
    }

    /// Straight lines through `points`.
    pub fn line(&mut self, points: &[[f32; 2]], line: Paint, thick: f32) -> &mut Self {
        self.shape("path", |o| {
            o.raw("points", &list(points.iter().map(|p| numbers(p))));
            o.raw("line", &line.json()).number("width", thick.into());
        })
    }

    /// The filled area within `points`.
    pub fn area(&mut self, points: &[[f32; 2]], fill: Paint) -> &mut Self {
        self.shape("path", |o| {
            o.raw("points", &list(points.iter().map(|p| numbers(p)))).raw("fill", &fill.json());
        })
    }

    /// A text beside, over or before the point `at`, which is on its baseline.
    pub fn text(&mut self, text: &str, at: [f32; 2], size: f32, align: Align, fill: Paint) -> &mut Self {
        let align = match align {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
        };
        self.shape("text", |o| {
            o.text("text", text).raw("at", &numbers(&at)).number("size", size.into());
            o.text("align", align).raw("fill", &fill.json());
        })
    }

    /// A picture of the package, by its file's name, in this rectangle.
    pub fn picture(&mut self, file: &str, at: [f32; 4]) -> &mut Self {
        self.shape("picture", |o| {
            o.text("file", file).raw("at", &numbers(&at));
        })
    }

    pub(crate) fn json(self) -> String {
        debug_assert!(self.shapes.len() < 256 << 10, "more than Candela takes at once");
        self.shapes.end()
    }
}

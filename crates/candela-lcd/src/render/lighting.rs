//! A dashboard in the colours of the lighting: two colours made from the lights of a
//! device (or of all of them) as they are now, which take the place of the theme's
//! `accent` and `secondary`, and optionally the lights themselves, blurred and dimmed,
//! as the background.
//!
//! The steps, each a function of its own so they can be checked one by one:
//!
//! 1. [`pick`]: the lights, in linear light and before brightness, give two colours.
//!    They are split in two halves along the way they are laid out, and each half
//!    gives one. A half's colour keeps the hue its lights share and their mean
//!    colourfulness, so a moving rainbow glides from hue to hue instead of turning
//!    grey where opposite hues would average out. White or grey lights give white or
//!    grey. Lights that are off or black give nothing ([`Picked::lit`]).
//! 2. [`Follow`]: the colours the screen shows glide to what the lights show over
//!    about a quarter of a second, but a sudden big change (a red flash) is taken at
//!    once. Lights that go dark keep their colours for a moment (a breathing effect
//!    never turns the screen back), then the layout's own colours come back softly.
//! 3. [`readable`]: the hue stays and the lightness goes up (on a light background:
//!    down) until the colour stands out from the layout's background by at least 3 to
//!    1, so rings, bars and numbers can be read whatever the lights do.
//! 4. [`backdrop`]: the lights spread over the screen as a small picture, each place
//!    taking the colours of the lights near it, and dimmed far enough that text and
//!    gauges stay readable over it. The renderer draws it stretched and smooth.

use super::layout::{Background, Color, Element, Layout, LitColours, Rgba8, Role};
use candela_core::color::{linear_to_srgb, srgb_to_linear};
use std::time::Duration;

/// One light as the lighting shows it now: where it is, in any space (only the
/// lights' places relative to each other count), and its colour in linear light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub x: f32,
    pub y: f32,
    pub rgb: [f32; 3],
}

/// A colour in Oklab: `l` is the lightness (0 black to 1 white), `a` and `b` the
/// colour. Hue and colourfulness are the angle and length of `(a, b)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lab {
    pub l: f32,
    pub a: f32,
    pub b: f32,
}

impl Lab {
    /// Linear-light sRGB (0..1 each) in Oklab.
    pub fn from_linear([r, g, b]: [f32; 3]) -> Lab {
        let (r, g, b) = (r.max(0.0), g.max(0.0), b.max(0.0));
        let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        Lab {
            l: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            a: 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            b: 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        }
    }

    /// Back to linear-light sRGB; may be outside 0..1 for colours no screen shows.
    pub fn to_linear(self) -> [f32; 3] {
        let l = (self.l + 0.396_337_78 * self.a + 0.215_803_76 * self.b).powi(3);
        let m = (self.l - 0.105_561_346 * self.a - 0.063_854_17 * self.b).powi(3);
        let s = (self.l - 0.089_484_18 * self.a - 1.291_485_5 * self.b).powi(3);
        [
            4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
            -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
            -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
        ]
    }

    pub fn from_rgba(c: Rgba8) -> Lab {
        let lin = |v: u8| srgb_to_linear(f32::from(v) / 255.0);
        Lab::from_linear([lin(c.r), lin(c.g), lin(c.b)])
    }

    /// The colour as 8-bit sRGB; colours outside what a screen shows lose
    /// colourfulness first, keeping their hue and lightness.
    pub fn to_rgba(self) -> Rgba8 {
        let [r, g, b] = self.in_gamut().to_linear();
        let enc = |v: f32| (linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0).round() as u8;
        Rgba8::rgb(enc(r), enc(g), enc(b))
    }

    pub fn chroma(self) -> f32 {
        self.a.hypot(self.b)
    }

    /// The same hue and lightness, as colourful as `c`.
    fn with_chroma(self, c: f32) -> Lab {
        let k = self.chroma();
        if k < 1e-6 { Lab { a: 0.0, b: 0.0, ..self } } else { Lab { a: self.a * c / k, b: self.b * c / k, ..self } }
    }

    fn fits(self) -> bool {
        self.to_linear().iter().all(|v| (-1e-4..=1.0 + 1e-4).contains(v))
    }

    /// The most colourful colour of this hue and lightness that sRGB has.
    fn in_gamut(self) -> Lab {
        let l = self.l.clamp(0.0, 1.0);
        let me = Lab { l, ..self };
        if me.fits() {
            return me;
        }
        let (mut lo, mut hi) = (0.0, me.chroma());
        for _ in 0..16 {
            let mid = (lo + hi) / 2.0;
            if me.with_chroma(mid).fits() { lo = mid } else { hi = mid }
        }
        me.with_chroma(lo)
    }

    /// How far apart two colours look (Oklab's distance; 0.02 is about as little
    /// as anybody sees).
    pub fn distance(self, o: Lab) -> f32 {
        ((self.l - o.l).powi(2) + (self.a - o.a).powi(2) + (self.b - o.b).powi(2)).sqrt()
    }

    fn lerp(self, o: Lab, t: f32) -> Lab {
        Lab { l: self.l + (o.l - self.l) * t, a: self.a + (o.a - self.a) * t, b: self.b + (o.b - self.b) * t }
    }
}

/// The relative luminance of an 8-bit sRGB colour, as contrast ratios use it.
pub fn luminance(c: Rgba8) -> f32 {
    let lin = |v: u8| srgb_to_linear(f32::from(v) / 255.0);
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// The contrast ratio of two luminances: 1 (the same) to 21 (black and white).
pub fn contrast(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// How far colours must stand out from the background.
pub const MIN_CONTRAST: f32 = 3.0;
/// Lights less colourful than this count as white or grey.
const NEUTRAL: f32 = 0.035;
/// Below this lightness a light counts as off; above the second fully lit.
const DARK: f32 = 0.12;
const LIT: f32 = 0.22;
/// A half whose hues agree less than this (the length of their mean against their
/// mean colourfulness) has no hue of its own: its strongest hue stands for it.
const COHERENT: f32 = 0.35;

/// What the lights give: two colours and how lit they are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Picked {
    pub accent: Lab,
    pub secondary: Lab,
    /// 0 (off or black) to 1 (lit), from the brighter lights.
    pub lit: f32,
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The colour of a group of lights: their mean lightness and colourfulness, in the
/// hue they share. `None` when all are dark.
fn colour_of(lights: &[(Lab, f32)]) -> Option<Lab> {
    let total: f32 = lights.iter().map(|(_, w)| w).sum();
    if total <= 1e-6 {
        return None;
    }
    // Mostly white or grey lights are white or grey; otherwise the coloured ones
    // decide, so a few white ones among them don't wash the colour out.
    let grey = |lab: &Lab| lab.chroma() < NEUTRAL;
    let neutral: f32 = lights.iter().filter(|(lab, _)| grey(lab)).map(|(_, w)| w).sum();
    if neutral >= 0.7 * total {
        let l = lights.iter().filter(|(lab, _)| grey(lab)).map(|(lab, w)| lab.l * w).sum::<f32>() / neutral;
        return Some(Lab { l, a: 0.0, b: 0.0 });
    }
    let coloured: Vec<(Lab, f32)> = lights.iter().copied().filter(|(lab, _)| !grey(lab)).collect();
    let lights = &coloured[..];
    let total: f32 = lights.iter().map(|(_, w)| w).sum();
    if total <= 1e-6 {
        return None;
    }
    let (mut l, mut a, mut b, mut c) = (0.0, 0.0, 0.0, 0.0);
    for (lab, w) in lights {
        l += lab.l * w;
        a += lab.a * w;
        b += lab.b * w;
        c += lab.chroma() * w;
    }
    let (l, a, b, c) = (l / total, a / total, b / total, c / total);
    if c < NEUTRAL {
        return Some(Lab { l, a: 0.0, b: 0.0 });
    }
    let mean = Lab { l, a, b };
    if mean.chroma() >= COHERENT * c {
        return Some(mean.with_chroma(c));
    }
    // Hues all round the circle: the strongest of 24 hues (each with its neighbours)
    // stands for them, in the hue its own lights share.
    const BINS: usize = 24;
    let mut bins = [0f32; BINS];
    let bin = |lab: &Lab| {
        let h = lab.b.atan2(lab.a).rem_euclid(std::f32::consts::TAU);
        ((h / std::f32::consts::TAU * BINS as f32) as usize).min(BINS - 1)
    };
    for (lab, w) in lights {
        bins[bin(lab)] += w * lab.chroma();
    }
    let around = |i: usize| bins[(i + BINS - 1) % BINS] + bins[i] * 2.0 + bins[(i + 1) % BINS];
    let best = (0..BINS).max_by(|&i, &j| around(i).total_cmp(&around(j))).unwrap_or(0);
    let near = |lab: &Lab| {
        let d = (bin(lab) + BINS - best) % BINS;
        d <= 1 || d == BINS - 1
    };
    let own: Vec<(Lab, f32)> = lights.iter().copied().filter(|(lab, _)| near(lab)).collect();
    let n: f32 = own.iter().map(|(_, w)| w).sum();
    let (a, b) = own.iter().fold((0.0, 0.0), |(a, b), (lab, w)| (a + lab.a * w, b + lab.b * w));
    Some(Lab { l, a: a / n.max(1e-6), b: b / n.max(1e-6) }.with_chroma(c))
}

/// The two colours of the lights, or `None` when there are none. The lights are split
/// in two halves along their longer extent (the first ones by position for a strip or
/// a ring of lights the same); each half gives a colour, a half that is dark the
/// other's. Two colours that look alike become one and a deeper one of it.
pub fn pick(lights: &[Light]) -> Option<Picked> {
    if lights.is_empty() {
        return None;
    }
    let labs: Vec<Lab> = lights.iter().map(|l| Lab::from_linear(l.rgb)).collect();
    // How lit: the brighter lights decide, so a keyboard lit only under a few keys
    // still counts as lit.
    let mut ls: Vec<f32> = labs.iter().map(|l| l.l).collect();
    ls.sort_by(f32::total_cmp);
    let peak = ls[((ls.len() - 1) as f32 * 0.9).round() as usize];
    let lit = smoothstep(DARK, LIT, peak);
    let (x0, x1) = lights.iter().fold((f32::MAX, f32::MIN), |(a, b), l| (a.min(l.x), b.max(l.x)));
    let (y0, y1) = lights.iter().fold((f32::MAX, f32::MIN), |(a, b), l| (a.min(l.y), b.max(l.y)));
    let along_x = x1 - x0 >= y1 - y0;
    let mut order: Vec<usize> = (0..lights.len()).collect();
    let key = |i: usize| if along_x { (lights[i].x, lights[i].y) } else { (lights[i].y, lights[i].x) };
    order.sort_by(|&i, &j| key(i).0.total_cmp(&key(j).0).then(key(i).1.total_cmp(&key(j).1)).then(i.cmp(&j)));
    // A light's weight: dark ones count little, so the colour is that of the lights
    // that are on.
    let weighed = |ids: &[usize]| -> Vec<(Lab, f32)> { ids.iter().map(|&i| (labs[i], smoothstep(0.08, 0.35, labs[i].l))).collect() };
    let half = order.len().div_ceil(2);
    let (first, second) = order.split_at(half);
    let first_colour = colour_of(&weighed(first));
    let second_colour = if second.is_empty() { None } else { colour_of(&weighed(second)) };
    let (accent, secondary) = match (first_colour, second_colour) {
        (Some(a), Some(b)) => (a, b),
        (Some(a), None) | (None, Some(a)) => (a, a),
        (None, None) => {
            // All quite dark: the plain mean, for the colour they would have.
            let all: Vec<(Lab, f32)> = labs.iter().map(|l| (*l, 1.0)).collect();
            let c = colour_of(&all).unwrap_or(Lab { l: 0.0, a: 0.0, b: 0.0 });
            (c, c)
        }
    };
    let secondary = if accent.distance(secondary) < 0.04 { deeper(accent) } else { secondary };
    Some(Picked { accent, secondary, lit })
}

/// A second colour for lights in one colour: the same hue, a little deeper.
fn deeper(c: Lab) -> Lab {
    Lab { l: (c.l - 0.14).max(0.2), ..c }.with_chroma(c.chroma() * 1.1)
}

/// The colour of a second line beside one in the accent, such as the graphics card's in a
/// chart of both: the secondary colour where it is clearly another one, else the accent
/// halfway to the theme's text colour (to its background for an accent as light as the
/// text), for lights in one colour must not give two lines nobody can tell apart.
pub fn second_line(accent: Rgba8, secondary: Rgba8, text: Rgba8, background: Rgba8) -> Rgba8 {
    let apart = |c: Rgba8| Lab::from_rgba(accent).distance(Lab::from_rgba(c));
    let paler = accent.lerp(text, 0.5);
    if apart(secondary) >= 0.2 {
        secondary
    } else if apart(paler) >= 0.1 {
        paler
    } else {
        accent.lerp(background, 0.45)
    }
}

/// The colour `c` in its own hue, lighter (or darker, `light` false) until it stands
/// out from a background of luminance `background` by [`MIN_CONTRAST`]. It never gets
/// lighter than it must (or darker), and never further than white (black) allows.
pub fn readable(c: Lab, background: f32, light: bool) -> Rgba8 {
    let good = |l: f32| contrast(luminance(Lab { l, ..c }.to_rgba()), background) >= MIN_CONTRAST;
    let start = c.l.clamp(0.0, 1.0);
    let own = Lab { l: start, ..c }.to_rgba();
    if good(start) && (luminance(own) > background) == light {
        return own;
    }
    let (mut lo, mut hi) = if light { (start, 1.0) } else { (0.0, start) };
    if !good(if light { hi } else { lo }) {
        // Not even white (black) is enough: as far as it goes.
        return Lab { l: if light { 1.0 } else { 0.0 }, ..c }.to_rgba();
    }
    for _ in 0..18 {
        let mid = (lo + hi) / 2.0;
        let ok = good(mid);
        match (light, ok) {
            (true, true) | (false, false) => hi = mid,
            (true, false) | (false, true) => lo = mid,
        }
    }
    Lab { l: if light { hi } else { lo }, ..c }.to_rgba()
}

/// How the screen's colours follow the lights over time.
#[derive(Clone, Debug, Default)]
pub struct Follow {
    shown: Option<(Lab, Lab)>,
    target: Option<(Lab, Lab)>,
    /// How much of the lights' colours shows (0: the layout's own) and how much
    /// should.
    amount: f32,
    lit: f32,
    /// When the lights went dark (`lit` near 0), while they are.
    dark_since: Option<Duration>,
    last: Option<Duration>,
}

/// A change this big is taken at once (a flash), smaller ones glide.
const SNAP: f32 = 0.25;
/// The glide's time constant: most of the way in a quarter of a second.
const GLIDE_S: f32 = 0.08;
/// Lights that went dark keep their colours this long (a breathing effect's dark
/// moment), then the layout's own come back over [`FADE_BACK_S`].
const DARK_HOLD: Duration = Duration::from_millis(1200);
const FADE_BACK_S: f32 = 0.8;

impl Follow {
    /// What the lights show now (`None`: nothing to show, as dark), at time `t`.
    pub fn hear(&mut self, picked: Option<Picked>, t: Duration) {
        self.step(t);
        let lit = picked.map_or(0.0, |p| p.lit);
        if lit > 0.0 {
            let p = picked.expect("lit only with a pick");
            let target = (p.accent, p.secondary);
            let jump = self.shown.is_none_or(|(a, s)| a.distance(target.0).max(s.distance(target.1)) > SNAP);
            if jump {
                self.shown = Some(target);
            }
            self.target = Some(target);
            self.dark_since = None;
        } else if self.dark_since.is_none() {
            self.dark_since = Some(t);
        }
        self.lit = lit;
        // Back from dark at once: the first colours lit show as they are.
        if lit > 0.0 && self.amount < 0.02 {
            self.shown = self.target;
            self.amount = lit;
        }
    }

    /// Moves the glide on to time `t`.
    pub fn step(&mut self, t: Duration) {
        let dt = self.last.map_or(0.0, |l| t.saturating_sub(l).as_secs_f32()).min(1.0);
        self.last = Some(t);
        if let (Some((a, s)), Some((ta, ts))) = (self.shown, self.target) {
            let k = 1.0 - (-dt / GLIDE_S).exp();
            let (a, s) = (a.lerp(ta, k), s.lerp(ts, k));
            // The last bit nobody sees: there.
            let there = a.distance(ta) < 0.004 && s.distance(ts) < 0.004;
            self.shown = Some(if there { (ta, ts) } else { (a, s) });
        }
        let hold_end = self.dark_since.map(|since| since + DARK_HOLD);
        let want = match hold_end {
            Some(end) if t < end => self.amount.max(self.lit),
            _ => self.lit,
        };
        if want > self.amount {
            let k = 1.0 - (-dt / GLIDE_S).exp();
            self.amount = if self.amount < 0.02 { want } else { self.amount + (want - self.amount) * k };
            if want - self.amount < 0.01 {
                self.amount = want;
            }
        } else if want < self.amount {
            // Only the time after the hold fades.
            let fading = hold_end.map_or(dt, |end| t.saturating_sub(end).as_secs_f32().min(dt));
            self.amount = (self.amount - fading / FADE_BACK_S).max(want);
        }
    }

    /// The colours to show now and how much of them, `None` while nothing of the
    /// lights shows.
    pub fn shown(&self) -> Option<(Lab, Lab, f32)> {
        let (a, s) = self.shown?;
        (self.amount > 0.0).then_some((a, s, self.amount))
    }

    /// Whether the colours still glide or fade: more pictures to draw.
    pub fn moving(&self) -> bool {
        let gliding = matches!((self.shown, self.target), (Some(a), Some(b)) if a != b);
        let fading = match self.dark_since {
            Some(_) => self.amount > self.lit,
            None => (self.amount - self.lit).abs() > 1e-3,
        };
        gliding || fading
    }
}

/// The lights as a small picture over the screen, `cols` × `rows` cells of 8-bit sRGB
/// (row by row from the top). Each cell takes the lights near it, the nearest most,
/// so there are no dark holes between them; the lights at the edge of the group meet
/// the edge of the screen. The picture is dimmed to at most [`BACKDROP_LUMINANCE`]
/// so that what is drawn over it stays readable.
pub fn backdrop(lights: &[Light], cols: u32, rows: u32) -> Vec<u8> {
    let (cols, rows) = (cols.max(1), rows.max(1));
    let mut out = Vec::with_capacity((cols * rows * 3) as usize);
    let (x0, x1) = lights.iter().fold((f32::MAX, f32::MIN), |(a, b), l| (a.min(l.x), b.max(l.x)));
    let (y0, y1) = lights.iter().fold((f32::MAX, f32::MIN), |(a, b), l| (a.min(l.y), b.max(l.y)));
    let norm = |v: f32, lo: f32, hi: f32| if hi - lo > 1e-6 { (v - lo) / (hi - lo) } else { 0.5 };
    let placed: Vec<(f32, f32, [f32; 3])> = lights.iter().map(|l| (norm(l.x, x0, x1), norm(l.y, y0, y1), l.rgb)).collect();
    // About the gap between lights, never less than a fifth of the screen.
    let spread = (1.0 / (placed.len().max(1) as f32).sqrt()).max(0.2);
    let k = 1.0 / (2.0 * spread * spread);
    for r in 0..rows {
        for c in 0..cols {
            let (x, y) = ((c as f32 + 0.5) / cols as f32, (r as f32 + 0.5) / rows as f32);
            let (mut sum, mut total) = ([0f32; 3], 0f32);
            for (lx, ly, rgb) in &placed {
                let w = (-((x - lx).powi(2) + (y - ly).powi(2)) * k).exp() + 1e-9;
                for i in 0..3 {
                    sum[i] += rgb[i] * w;
                }
                total += w;
            }
            let rgb = if total > 0.0 { sum.map(|v| v / total * BACKDROP_DIM) } else { [0.0; 3] };
            // A little greyer, so a colour drawn over lights of its own hue stands out.
            let y_now = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
            let rgb = rgb.map(|v| v + (y_now - v) * BACKDROP_GREY);
            let cap = if y_now > BACKDROP_LUMINANCE { BACKDROP_LUMINANCE / y_now } else { 1.0 };
            out.extend(rgb.map(|v| (linear_to_srgb((v * cap).clamp(0.0, 1.0)) * 255.0).round() as u8));
        }
    }
    out
}

/// How much of the lights' light the background keeps, and the most luminance a
/// place of it may have: white text stands out from it by 15 to 1, and a colour in the
/// lights' own hue still by 3 to 1 ([`readable`] sees to it) without looking lost in them.
const BACKDROP_DIM: f32 = 0.1;
pub const BACKDROP_LUMINANCE: f32 = 0.02;
/// How far the background's colours go toward grey.
const BACKDROP_GREY: f32 = 0.25;

/// The cells of a [`backdrop`] for a screen of `width` × `height`: 24 along the
/// longer side.
pub fn backdrop_size(width: u32, height: u32) -> (u32, u32) {
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    let long = w.max(h);
    (((24.0 * w / long).round() as u32).max(2), ((24.0 * h / long).round() as u32).max(2))
}

/// Whether the layout's texts are light (on a dark background): its colours then go
/// lighter to stand out, else darker.
fn light_text(layout: &Layout) -> bool {
    luminance(layout.theme.clone().unwrap_or_default().text) > 0.35
}

/// The luminance of a layout's background as colours have to stand out from it: its
/// colour, the mean of a gradient's colours (each over black, as drawn), the theme's
/// background behind a picture.
pub fn background_luminance(layout: &Layout) -> f32 {
    let theme = layout.theme.clone().unwrap_or_default();
    let over_black = |c: Color| {
        let c = c.in_theme(&theme);
        let k = f32::from(c.a) / 255.0;
        luminance(c) * k
    };
    match &layout.background {
        Background::Solid { color } => over_black(*color),
        Background::LinearGradient { stops, .. } | Background::RadialGradient { stops, .. } if !stops.is_empty() => {
            stops.iter().map(|s| over_black(s.color)).sum::<f32>() / stops.len() as f32
        }
        Background::LinearGradient { .. } | Background::RadialGradient { .. } => 0.0,
        Background::Image { dim, .. } => luminance(theme.background) * (1.0 - dim.clamp(0.0, 1.0)),
    }
}

/// The lights as the background of `layout`: as [`backdrop`] made them, but light
/// for a layout with dark texts (a light theme), which would vanish on them.
pub fn backdrop_for(layout: &Layout, rgb: &[u8]) -> Vec<u8> {
    if light_text(layout) {
        return rgb.to_vec();
    }
    rgb.iter().map(|&v| 255 - ((255 - u32::from(v)) * 3 / 10) as u8).collect()
}

/// The lighting's colours as `layout` is drawn in them: readable on its background,
/// or on the lights where they are the background (`backdrop`, RGBA as drawn), and on
/// the see-through boxes (tiles) the layout puts over it.
pub fn lit_colours(layout: &Layout, lighting: &Lighting, backdrop: Option<&[u8]>) -> LitColours {
    let light = light_text(layout);
    let own = background_luminance(layout);
    let pick = |a: f32, b: f32| if light { a.max(b) } else { a.min(b) };
    let behind = backdrop.map_or(own, |px| {
        px.chunks_exact(4).map(|p| luminance(Rgba8::rgb(p[0], p[1], p[2]))).fold(own, pick)
    });
    let behind = tiles_over(layout, behind).into_iter().fold(behind, pick);
    LitColours {
        accent: readable(lighting.accent, behind, light),
        secondary: readable(lighting.secondary, behind, light),
        amount: lighting.amount.clamp(0.0, 1.0),
    }
}

/// The luminance of the layout's see-through boxes (rectangles filled at half opacity
/// or less, such as the tiles behind a gauge and its numbers) over a background of
/// luminance `behind`, taken as grey. Boxes in the accent or secondary colour, which
/// change with the lights, don't count.
fn tiles_over(layout: &Layout, behind: f32) -> Vec<f32> {
    let theme = layout.theme.clone().unwrap_or_default();
    let grey = linear_to_srgb(behind.clamp(0.0, 1.0));
    let follows = |c: &Color| matches!(c, Color::Theme(r) | Color::Faded(r, _) if matches!(r, Role::Accent | Role::Secondary));
    layout
        .elements
        .iter()
        .filter_map(|e| match e {
            Element::Rect(r) => r.fill.filter(|c| !follows(c)),
            _ => None,
        })
        .map(|c| c.in_theme(&theme))
        .filter(|c| c.a <= 128)
        .map(|c| {
            let a = f32::from(c.a) / 255.0;
            let over = |v: u8| srgb_to_linear(grey * (1.0 - a) + f32::from(v) / 255.0 * a);
            0.2126 * over(c.r) + 0.7152 * over(c.g) + 0.0722 * over(c.b)
        })
        .collect()
}

/// What a screen shows of the lighting at a moment, handed to the renderer
/// ([`super::Renderer::set_lighting`]): the two colours as the lights have them
/// (the renderer makes them readable on its layout), how much of them shows, and the
/// background when the lights are the background.
#[derive(Clone, Debug, PartialEq)]
pub struct Lighting {
    pub accent: Lab,
    pub secondary: Lab,
    /// 0 (the layout's own colours) to 1.
    pub amount: f32,
    pub backdrop: Option<Backdrop>,
}

/// The lights as a picture behind the layout (see [`backdrop`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backdrop {
    pub cols: u32,
    pub rows: u32,
    pub rgb: Vec<u8>,
}

impl Lighting {
    /// Whether a screen showing `other` would look the same as one showing this: the
    /// colours within a step nobody sees, the amount within a 64th, the background
    /// within two steps of 255 everywhere.
    pub fn looks_like(&self, other: &Lighting) -> bool {
        let close = |a: Lab, b: Lab| a.distance(b) < 0.006;
        let same_backdrop = match (&self.backdrop, &other.backdrop) {
            (None, None) => true,
            (Some(a), Some(b)) => {
                a.cols == b.cols && a.rows == b.rows && a.rgb.iter().zip(&b.rgb).all(|(x, y)| x.abs_diff(*y) <= 2)
            }
            _ => false,
        };
        close(self.accent, other.accent)
            && close(self.secondary, other.secondary)
            && (self.amount * 64.0).round() == (other.amount * 64.0).round()
            && same_backdrop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lin(hex: &str) -> [f32; 3] {
        let c = Rgba8::from_hex(hex).unwrap();
        [c.r, c.g, c.b].map(|v| srgb_to_linear(f32::from(v) / 255.0))
    }

    /// A row of `n` lights, each `colour(i)`.
    fn row(n: usize, colour: impl Fn(usize) -> [f32; 3]) -> Vec<Light> {
        (0..n).map(|i| Light { x: i as f32, y: 0.0, rgb: colour(i) }).collect()
    }

    fn hue(c: Lab) -> f32 {
        c.b.atan2(c.a).to_degrees().rem_euclid(360.0)
    }

    fn hue_gap(a: f32, b: f32) -> f32 {
        let d = (a - b).rem_euclid(360.0);
        d.min(360.0 - d)
    }

    /// A rainbow along `n` lights, moved on by `phase` (0..1 a whole turn).
    fn rainbow(n: usize, phase: f32, turns: f32) -> Vec<Light> {
        row(n, |i| {
            let h = (i as f32 / n as f32 * turns + phase).rem_euclid(1.0) * std::f32::consts::TAU;
            // A bright, colourful Oklab colour of that hue, as lights show it.
            Lab { l: 0.72, a: 0.13 * h.cos(), b: 0.13 * h.sin() }.in_gamut().to_linear().map(|v| v.clamp(0.0, 1.0))
        })
    }

    #[test]
    fn oklab_goes_there_and_back() {
        for hex in ["#ff0000", "#00ff00", "#0000ff", "#2fd1ff", "#808080", "#ffffff", "#000000", "#ffd23f"] {
            let c = Rgba8::from_hex(hex).unwrap();
            let back = Lab::from_rgba(c).to_rgba();
            assert!(c.r.abs_diff(back.r) <= 1 && c.g.abs_diff(back.g) <= 1 && c.b.abs_diff(back.b) <= 1, "{hex}: {back:?}");
        }
        assert!((Lab::from_rgba(Rgba8::WHITE).l - 1.0).abs() < 0.01);
    }

    #[test]
    fn lights_in_one_colour_give_that_colour_and_a_deeper_one() {
        let p = pick(&row(8, |_| lin("#ff2000"))).unwrap();
        assert_eq!(p.lit, 1.0);
        let red = Lab::from_linear(lin("#ff2000"));
        assert!(p.accent.distance(red) < 0.01, "{:?}", p.accent);
        assert!(hue_gap(hue(p.secondary), hue(red)) < 3.0);
        assert!(p.secondary.l < p.accent.l - 0.1, "the second colour is deeper");
    }

    #[test]
    fn two_halves_in_two_colours_give_both() {
        let p = pick(&row(10, |i| if i < 5 { lin("#0040ff") } else { lin("#ff0040") })).unwrap();
        assert!(hue_gap(hue(p.accent), hue(Lab::from_linear(lin("#0040ff")))) < 3.0);
        assert!(hue_gap(hue(p.secondary), hue(Lab::from_linear(lin("#ff0040")))) < 3.0);
    }

    #[test]
    fn white_or_grey_lights_give_white_or_grey() {
        for hex in ["#ffffff", "#9a9a9a", "#fff4f0"] {
            let p = pick(&row(6, |_| lin(hex))).unwrap();
            assert!(p.accent.chroma() < 1e-6 && p.secondary.chroma() < 1e-6, "{hex}: {p:?}");
        }
        // Mostly white with a little colour here and there: still white.
        let p = pick(&row(12, |i| if i == 3 { lin("#ff0000") } else { lin("#ffffff") })).unwrap();
        assert!(p.accent.chroma() < NEUTRAL, "{p:?}");
    }

    #[test]
    fn lights_off_or_black_are_dark() {
        assert!(pick(&[]).is_none());
        assert_eq!(pick(&row(8, |_| [0.0; 3])).unwrap().lit, 0.0);
        assert_eq!(pick(&row(8, |_| lin("#030303"))).unwrap().lit, 0.0);
        // A keyboard lit under a few keys only is lit.
        let p = pick(&row(100, |i| if i % 9 == 0 { lin("#00ff60") } else { [0.0; 3] })).unwrap();
        assert!(p.lit > 0.99, "{}", p.lit);
        assert!(hue_gap(hue(p.accent), hue(Lab::from_linear(lin("#00ff60")))) < 3.0, "the lit keys' colour, not black's");
    }

    #[test]
    fn opposite_hues_never_average_to_grey() {
        // Red and cyan lights mixed in each half: the colour keeps its colourfulness.
        let p = pick(&row(16, |i| if i % 2 == 0 { lin("#ff0000") } else { lin("#00ffff") })).unwrap();
        assert!(p.accent.chroma() > 0.1, "{:?}", p.accent);
        // A whole rainbow in each half.
        let p = pick(&rainbow(48, 0.0, 4.0)).unwrap();
        assert!(p.accent.chroma() > 0.1 && p.secondary.chroma() > 0.1, "{p:?}");
    }

    #[test]
    fn a_moving_rainbow_glides_from_hue_to_hue() {
        // A rainbow wave over 24 lights moves on a little each sample (15 a second):
        // the colours move on a little each time too, never jumping.
        let mut last: Option<Picked> = None;
        for step in 0..120 {
            let p = pick(&rainbow(24, step as f32 / 120.0, 1.0)).unwrap();
            assert!(p.accent.chroma() > 0.1 && p.secondary.chroma() > 0.1, "step {step}");
            if let Some(l) = last {
                assert!(hue_gap(hue(p.accent), hue(l.accent)) < 8.0, "step {step}: {} to {}", hue(l.accent), hue(p.accent));
                assert!(hue_gap(hue(p.secondary), hue(l.secondary)) < 8.0, "step {step}");
            }
            last = Some(p);
        }
    }

    #[test]
    fn colours_stand_out_from_the_background_in_their_own_hue() {
        let bg = luminance(Rgba8::from_hex("#0b0f17").unwrap());
        // Dark blue, the hard case, and others.
        for hex in ["#0000ff", "#0000a0", "#200040", "#ff0000", "#00ff00", "#202020", "#ffffff"] {
            let c = Lab::from_linear(lin(hex));
            let out = readable(c, bg, true);
            assert!(contrast(luminance(out), bg) >= MIN_CONTRAST - 0.01, "{hex} became {}", out.to_hex());
            let o = Lab::from_rgba(out);
            if c.chroma() > 0.05 {
                assert!(hue_gap(hue(o), hue(c)) < 6.0, "{hex}: hue {} to {}", hue(c), hue(o));
            }
        }
        // Already readable: as it is.
        let green = Rgba8::from_hex("#00ff00").unwrap();
        assert_eq!(readable(Lab::from_rgba(green), bg, true), green);
        // On a light background colours go darker instead.
        let paper = luminance(Rgba8::from_hex("#eef3f8").unwrap());
        let out = readable(Lab::from_linear(lin("#ffd23f")), paper, false);
        assert!(contrast(luminance(out), paper) >= MIN_CONTRAST - 0.01, "{}", out.to_hex());
    }

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    fn colours(hex: &str) -> Picked {
        pick(&row(4, |_| lin(hex))).unwrap()
    }

    #[test]
    fn a_small_change_glides_over_a_quarter_of_a_second() {
        let mut f = Follow::default();
        f.hear(Some(colours("#ff0000")), ms(0));
        let start = f.shown().unwrap().0;
        let next = colours("#ff3000");
        f.hear(Some(next), ms(10));
        f.step(ms(60));
        let mid = f.shown().unwrap().0;
        assert!(mid.distance(start) > 0.005 && mid.distance(next.accent) > 0.005, "on its way");
        assert!(f.moving());
        f.step(ms(400));
        assert!(f.shown().unwrap().0.distance(next.accent) < 0.005, "there after a while");
        assert!(!f.moving());
    }

    #[test]
    fn a_sudden_flash_shows_at_once() {
        let mut f = Follow::default();
        f.hear(Some(colours("#0040ff")), ms(0));
        f.step(ms(500));
        let red = colours("#ff0000");
        f.hear(Some(red), ms(510));
        assert!(f.shown().unwrap().0.distance(red.accent) < 1e-6);
    }

    #[test]
    fn dark_lights_keep_their_colours_a_moment_then_the_layouts_come_back_softly() {
        let mut f = Follow::default();
        f.hear(Some(colours("#00ff80")), ms(0));
        assert_eq!(f.shown().unwrap().2, 1.0);
        f.hear(Some(Picked { lit: 0.0, ..colours("#000000") }), ms(100));
        // A breathing effect's dark moment: nothing changes.
        f.step(ms(900));
        assert_eq!(f.shown().unwrap().2, 1.0);
        // Then softly back.
        f.step(ms(1700));
        let half = f.shown().unwrap().2;
        assert!(half > 0.0 && half < 1.0, "{half}");
        assert!(f.moving());
        f.step(ms(3000));
        assert!(f.shown().is_none());
        assert!(!f.moving());
        // Lit again: at once.
        f.hear(Some(colours("#ff00ff")), ms(4000));
        assert_eq!(f.shown().unwrap().2, 1.0);
    }

    #[test]
    fn the_backdrop_spreads_the_lights_and_stays_dark() {
        let lights = [
            Light { x: 0.0, y: 0.5, rgb: lin("#ff0000") },
            Light { x: 1.0, y: 0.5, rgb: lin("#0000ff") },
        ];
        let (cols, rows) = (8, 4);
        let cells = backdrop(&lights, cols, rows);
        assert_eq!(cells.len(), (cols * rows * 3) as usize);
        let at = |c: u32, r: u32| {
            let i = ((r * cols + c) * 3) as usize;
            Rgba8::rgb(cells[i], cells[i + 1], cells[i + 2])
        };
        // Red at the left edge, blue at the right, both dark enough for text.
        assert!(at(0, 2).r > at(0, 2).b && at(7, 2).b > at(7, 2).r);
        for r in 0..rows {
            for c in 0..cols {
                assert!(luminance(at(c, r)) <= BACKDROP_LUMINANCE + 0.002, "{:?}", at(c, r));
                assert!(contrast(1.0, luminance(at(c, r))) >= 10.0);
            }
        }
        assert_eq!(backdrop_size(480, 480), (24, 24));
        assert_eq!(backdrop_size(1920, 480), (24, 6));
    }

    #[test]
    fn changes_too_small_to_see_look_the_same() {
        let a = Lighting { accent: Lab::from_rgba(Rgba8::rgb(200, 30, 30)), secondary: Lab::from_rgba(Rgba8::rgb(90, 0, 0)), amount: 1.0, backdrop: None };
        let mut b = a.clone();
        b.accent.l += 0.001;
        assert!(a.looks_like(&b));
        b.accent.l += 0.05;
        assert!(!a.looks_like(&b));
        let mut c = a.clone();
        c.amount = 0.5;
        assert!(!a.looks_like(&c));
    }

    fn preset(id: &str) -> Layout {
        crate::render::defaults::presets().into_iter().find(|p| p.id == id).unwrap().layout
    }

    fn fixed(c: &crate::render::Color) -> Rgba8 {
        match c {
            crate::render::Color::Fixed(c) => *c,
            other => panic!("not resolved: {other:?}"),
        }
    }

    #[test]
    fn colours_stand_out_on_the_tiles_over_the_lights_too() {
        // square_three puts its numbers on see-through tiles, lighter than what is behind.
        let layout = preset("square_three");
        let lights = row(12, |_| lin("#0040ff"));
        let picked = pick(&lights).unwrap();
        let (cols, rows) = backdrop_size(480, 480);
        let cells = backdrop_for(&layout, &backdrop(&lights, cols, rows));
        let rgba: Vec<u8> = cells.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect();
        let lighting = Lighting { accent: picked.accent, secondary: picked.secondary, amount: 1.0, backdrop: None };
        let lit = lit_colours(&layout, &lighting, Some(&rgba));
        let behind = cells.chunks_exact(3).map(|c| luminance(Rgba8::rgb(c[0], c[1], c[2]))).fold(0.0, f32::max);
        let tile = tiles_over(&layout, behind).into_iter().fold(behind, f32::max);
        assert!(tile > behind, "the tiles are lighter");
        for c in [lit.accent, lit.secondary] {
            assert!(contrast(luminance(c), tile) >= MIN_CONTRAST - 0.01, "{c:?} on {tile}");
        }
        assert!(hue_gap(hue(Lab::from_rgba(lit.accent)), hue(Lab::from_linear(lin("#0040ff")))) < 8.0, "still blue");
    }

    /// What the website's twin (web/js/lib/lcd-lighting.js) must give too: its test
    /// has the same lights and layout.
    #[test]
    fn lights_all_one_orange_red_on_square_gauges() {
        let layout = preset("square_gauges");
        let picked = pick(&row(16, |_| lin("#ff2000"))).unwrap();
        let lit = lit_colours(&layout, &Lighting { accent: picked.accent, secondary: picked.secondary, amount: 1.0, backdrop: None }, None);
        assert_eq!((lit.accent.to_hex(), lit.secondary.to_hex()), ("#ff2000".to_string(), "#c51600".to_string()));
    }

    #[test]
    fn decorations_follow_the_lighting_and_thresholds_keep_their_colours() {
        use crate::render::Element;
        let layout = preset("square_gauges");
        let (red, deep) = (Rgba8::rgb(255, 40, 40), Rgba8::rgb(160, 0, 20));
        let lit = layout.resolved_lit(Some(LitColours { accent: red, secondary: deep, amount: 1.0 }));
        let rings: Vec<_> = lit.elements.iter().filter_map(|e| if let Element::Ring(r) = e { Some(r) } else { None }).collect();
        // The CPU's ring ran from the accent over the secondary to critical, the GPU's
        // from good over warn to critical: both are in the lighting's colours now.
        let cpu: Vec<Rgba8> = rings[0].colors.iter().map(|s| fixed(&s.color)).collect();
        let gpu: Vec<Rgba8> = rings[1].colors.iter().map(|s| fixed(&s.color)).collect();
        assert_eq!(cpu, vec![red, deep, deep]);
        assert_eq!(gpu, vec![red, red.lerp(deep, 0.5), deep]);
        // A number's thresholds, and the texts here, keep theirs.
        let own = layout.resolved();
        for (a, b) in lit.elements.iter().zip(&own.elements) {
            match (a, b) {
                (Element::Value(x), Element::Value(y)) => assert_eq!(x.thresholds, y.thresholds),
                (Element::Text(x), Element::Text(y)) => assert_eq!(x.color, y.color),
                (Element::Rect(x), Element::Rect(y)) => assert_eq!(x.fill, y.fill),
                _ => {}
            }
        }
        // Nothing of the lighting: as the layout is.
        assert_eq!(layout.resolved_lit(Some(LitColours { accent: red, secondary: deep, amount: 0.0 })), own);
        assert_eq!(layout.resolved_lit(None), own);
        // Half-way: half-way between the layout's colours and the lighting's.
        let half = layout.resolved_lit(Some(LitColours { accent: red, secondary: deep, amount: 0.5 }));
        let Element::Ring(r) = half.elements.iter().find(|e| matches!(e, Element::Ring(_))).unwrap() else { unreachable!() };
        assert_eq!(fixed(&r.colors[0].color), crate::render::Theme::default().accent.lerp(red, 0.5));
    }

    #[test]
    fn two_lines_of_a_chart_stay_two_colours_each_with_its_dot() {
        use crate::render::Element;
        // Lights in one colour (the second one only deeper), in white, and in two.
        for (hex, two) in [("#ff2000", None), ("#0040ff", None), ("#ffffff", None), ("#ff2000", Some("#00c0ff"))] {
            let p = pick(&row(10, |i| lin(if i < 5 { hex } else { two.unwrap_or(hex) }))).unwrap();
            let layout = preset("square_chart");
            let lit = lit_colours(&layout, &Lighting { accent: p.accent, secondary: p.secondary, amount: 1.0, backdrop: None }, None);
            let drawn = layout.resolved_lit(Some(lit));
            let dots: Vec<Rgba8> = drawn.elements.iter().filter_map(|e| if let Element::Circle(c) = e { c.fill.as_ref().map(fixed) } else { None }).collect();
            let line = |group: &str| {
                let of = |e: &Element| matches!(e, Element::Sparkline(s) if s.group.as_deref() == Some(group));
                let Some(Element::Sparkline(s)) = drawn.elements.iter().find(|e| of(e)) else { panic!("no {group}") };
                fixed(&s.color)
            };
            assert_eq!(dots, vec![line("CPU"), line("GPU")], "{hex}: each dot in its line's colour");
            assert_eq!(dots[0], lit.accent);
            let apart = Lab::from_rgba(dots[0]).distance(Lab::from_rgba(dots[1]));
            assert!(apart >= 0.1, "{hex}: {dots:?} {apart} apart");
            assert!(contrast(luminance(dots[1]), background_luminance(&layout)) >= MIN_CONTRAST - 0.01, "{hex}: {:?}", dots[1]);
        }
    }

    #[test]
    fn a_line_in_good_on_its_own_takes_the_accent() {
        use crate::render::Element;
        let red = Rgba8::rgb(255, 32, 0);
        let lit = preset("square_big_number").resolved_lit(Some(LitColours { accent: red, secondary: Rgba8::rgb(197, 22, 0), amount: 1.0 }));
        let line = lit.elements.iter().find_map(|e| if let Element::Sparkline(s) = e { Some(fixed(&s.color)) } else { None });
        assert_eq!(line, Some(red));
    }

    #[test]
    fn fixed_colours_of_a_users_layout_stay() {
        let layout: Layout = serde_json::from_str(
            r##"{ "elements": [ { "type": "ring", "value": "v", "center": [0.5, 0.5], "radius": 0.4, "thickness": 0.05,
                 "colors": [ { "pos": 0, "color": "#12ab34" } ] },
               { "type": "bar", "value": "v", "rect": [0.1, 0.9, 0.8, 0.05] } ] }"##,
        )
        .unwrap();
        let red = Rgba8::rgb(255, 0, 0);
        let lit = layout.resolved_lit(Some(LitColours { accent: red, secondary: red, amount: 1.0 }));
        let crate::render::Element::Ring(r) = &lit.elements[0] else { unreachable!() };
        assert_eq!(fixed(&r.colors[0].color), Rgba8::from_hex("#12ab34").unwrap());
        // A bar without colours of its own takes the accent: the lighting's.
        let crate::render::Element::Bar(b) = &lit.elements[1] else { unreachable!() };
        assert_eq!(fixed(&b.colors[0].color), red);
    }

    fn lighting(hex: &str, background: bool) -> Lighting {
        let lights = row(8, |_| lin(hex));
        let p = pick(&lights).unwrap();
        Lighting {
            accent: p.accent,
            secondary: p.secondary,
            amount: 1.0,
            backdrop: background.then(|| Backdrop { cols: 4, rows: 4, rgb: super::backdrop(&lights, 4, 4) }),
        }
    }

    #[test]
    fn the_renderer_draws_in_the_lighting_and_only_again_when_it_looks_different() {
        use crate::device::LcdShape;
        use crate::render::Renderer;
        let layout: Layout = serde_json::from_str(
            r##"{ "smoothing_ms": 0, "background": { "type": "solid", "color": "#0b0f17" },
                 "elements": [ { "type": "bar", "value": "v", "rect": [0, 0.4, 1, 0.2], "rounding": 0 } ] }"##,
        )
        .unwrap();
        let mut r = Renderer::new(100, 100, LcdShape::Rectangle, layout).unwrap();
        let values = |_: &str| Some(100.0);
        let own = r.render(&values).pixel(50, 50).unwrap();
        assert!(r.set_lighting(Some(lighting("#0000ff", false))));
        let blue = r.render(&values).pixel(50, 50).unwrap();
        assert_ne!(blue, own);
        assert!(blue[2] > blue[0] && blue[2] > blue[1], "blue: {blue:?}");
        // Dark blue, raised until it stands out from the background.
        let bg = luminance(Rgba8::from_hex("#0b0f17").unwrap());
        assert!(contrast(luminance(Rgba8::rgb(blue[0], blue[1], blue[2])), bg) >= MIN_CONTRAST - 0.05);
        assert!(!r.set_lighting(Some(lighting("#0000ff", false))), "the same again changes nothing");
        // The background stays as it is: the layout's own.
        assert_eq!(r.render(&values).pixel(50, 5), Some([0x0b, 0x0f, 0x17]));
        // The lights as the background: dark red behind, the bar readable on it.
        assert!(r.set_lighting(Some(lighting("#ff0000", true))));
        let f = r.render(&values);
        let behind = f.pixel(50, 5).unwrap();
        assert!(behind[0] > behind[1] + 10 && behind[0] > behind[2] + 10, "{behind:?}");
        assert!(luminance(Rgba8::rgb(behind[0], behind[1], behind[2])) <= BACKDROP_LUMINANCE + 0.01);
        // No more lighting: as before.
        assert!(r.set_lighting(None));
        assert_eq!(r.render(&values).pixel(50, 50), Some(own));
    }

    #[test]
    fn a_picture_background_stays_under_the_lights() {
        use crate::device::LcdShape;
        use crate::render::Renderer;
        let layout: Layout = serde_json::from_str(r##"{ "background": { "type": "image", "image": "p" }, "elements": [] }"##).unwrap();
        let mut r = Renderer::new(40, 40, LcdShape::Rectangle, layout).unwrap();
        r.insert_image("p", &crate::Frame::solid(4, 4, [0, 200, 0]));
        r.set_lighting(Some(lighting("#ff0000", true)));
        assert_eq!(r.render(&|_: &str| None).pixel(20, 20), Some([0, 200, 0]));
    }

}

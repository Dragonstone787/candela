//! Lighting a ring port of the hub can run by itself.
//!
//! The service hands the hub one exact cycle of its lighting whenever the lighting
//! changes ([`candela_core::Device::offer_cycle`], worked out by the engine from
//! the effects that light it). Each LED port's part of that cycle is looked at
//! here, frame by frame, for something one of the hub's own effects shows:
//! - **breathing** (`02`): one picture whose brightness fades in and out, every LED
//!   in step (the hub breathes the colours of the port's colour report);
//! - **rainbow morph** (`04`): every LED of the port shows the same fully saturated
//!   colour, going round the colour wheel at an even pace;
//! - **rainbow** (`05`): fully saturated colours spread along the port, all going
//!   round the colour wheel at the same even pace.
//!
//! Anything else (a still picture, several colours taking turns, blinks, waves of
//! a palette, fire) isn't matched and goes out live. Only these three are matched:
//! the effect bytes above `05` are the same in lian-li-linux, FanControl.LianLi and
//! OpenRGB merge request 3304 for this hub, but none of them looks like one of
//! Candela's effects closely enough (description, section 4.6).
//!
//! What the hub's rainbow and rainbow morph look like on the fans is not in the
//! protocol description: that the rainbow spreads the colours along the port and
//! the morph fades all of it through them together is a guess from their names.
//!
//! The hub has five speeds and nothing says how long each takes, so the tables
//! below are **estimates**, to be corrected once someone times them on the hub
//! (the debug log says which step was chosen for which period).

use candela_core::Rgb;

/// Estimated seconds per breath at each of the hub's speeds, slowest first
/// (`02 01 00 FF FE`). GUESS: nobody has timed them yet.
pub(super) const BREATH_S: [f64; 5] = [8.0, 6.0, 4.0, 3.0, 2.0];
/// Estimated seconds per round of the colour wheel of the rainbow, slowest first.
/// GUESS: nobody has timed them yet.
pub(super) const RAINBOW_S: [f64; 5] = [20.0, 12.0, 8.0, 5.0, 3.0];
/// The same for the rainbow morph. GUESS: nobody has timed them yet.
pub(super) const MORPH_S: [f64; 5] = [20.0, 12.0, 8.0, 5.0, 3.0];
/// Lighting slower or faster than the nearest step by more than this factor stays
/// live: a breath of 20 s isn't one of 8, and live frames show slow fades well.
const MAX_SPEED_RATIO: f64 = 2.0;

/// How far a colour byte may be off the breathing picture scaled to the frame's
/// brightness: rounding, plus a share of the byte for colour curves.
const BREATH_SLACK: f64 = 4.0;
const BREATH_SLACK_SHARE: f64 = 0.06;
/// A breath goes at least this dark (of its brightest): the hub's breaths are
/// taken to fade out fully (GUESS, nothing says how deep they go).
const BREATH_DEEPEST: f64 = 0.3;
/// How far two breaths of one cycle may differ, as a share of the brightest.
const BREATH_ALIKE: f64 = 0.08;
/// Fewer frames than this per breath can't tell a breath from a blink.
const MIN_FRAMES_PER_BREATH: f64 = 8.0;
/// Below this average R+G+B per LED at its brightest the port counts as dark.
const MIN_ENERGY: f64 = 6.0;

/// Fully saturated: (max - min) / max at least this.
const MIN_SATURATION: f64 = 0.85;
/// The brightest channel at least this, for a hue that can be told.
const MIN_VALUE: u8 = 40;
/// The dimmest LED at least this share of the brightest: a steady brightness.
const STEADY_VALUE: f64 = 0.85;
/// How far a step round the wheel may be off the average step, in degrees, plus a
/// share of the step.
const HUE_SLACK: f64 = 4.0;
const HUE_SLACK_SHARE: f64 = 0.3;
/// Colours spread less than this many degrees along the port: the morph.
const MORPH_SPREAD: f64 = 20.0;

/// The hub's brightness levels, brightest first: share of full and byte.
const LEVELS: [(f64, u8); 4] = [(1.0, 0x00), (0.75, 0x01), (0.5, 0x02), (0.25, 0x03)];

/// One of the hub's own effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Breathing,
    RainbowMorph,
    Rainbow,
}

impl Kind {
    /// The effect byte (description, sections 4.3 and 4.6).
    pub(super) fn mode(self) -> u8 {
        match self {
            Kind::Breathing => 0x02,
            Kind::RainbowMorph => 0x04,
            Kind::Rainbow => 0x05,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Kind::Breathing => "breathing",
            Kind::RainbowMorph => "rainbow morph",
            Kind::Rainbow => "rainbow",
        }
    }

    /// Estimated seconds per breath or round at each speed, slowest first.
    pub(super) fn steps(self) -> &'static [f64; 5] {
        match self {
            Kind::Breathing => &BREATH_S,
            Kind::RainbowMorph => &MORPH_S,
            Kind::Rainbow => &RAINBOW_S,
        }
    }

    /// What one period is, for the log.
    pub(super) fn per(self) -> &'static str {
        match self {
            Kind::Breathing => "a breath",
            Kind::RainbowMorph | Kind::Rainbow => "a round of colours",
        }
    }
}

/// What one LED port is to run on the hub.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Builtin {
    pub kind: Kind,
    /// The hub's speed, an index into [`Kind::steps`] (and the driver's speeds),
    /// slowest first.
    pub speed: usize,
    /// The direction byte: `00` for colours going round the wheel one way, `01`
    /// the other. Which way the hub then goes is a guess; breathing has none.
    pub direction: u8,
    /// The brightness byte (`00` 100 %, `01` 75 %, `02` 50 %, `03` 25 %).
    pub brightness: u8,
    /// Breathing: the port's LEDs at their brightest, for its colour report.
    /// Empty for the rainbows, which take no colours.
    pub colors: Vec<Rgb>,
    /// Seconds per breath or round in Candela's lighting.
    pub period: f64,
}

impl Builtin {
    /// Whether `other` sets the hub up the same way. The engine works an unchanged
    /// cycle out again with a step of rounding here and there, which isn't worth
    /// sending again.
    pub(super) fn same(&self, other: &Builtin) -> bool {
        let near = |a: u8, b: u8| a.abs_diff(b) <= 3;
        self.kind == other.kind
            && self.speed == other.speed
            && self.direction == other.direction
            && self.brightness == other.brightness
            && self.colors.len() == other.colors.len()
            && self.colors.iter().zip(&other.colors).all(|(a, b)| near(a.r, b.r) && near(a.g, b.g) && near(a.b, b.b))
    }
}

/// The hub's effect for one LED port's part of an exact cycle: `frames` (the
/// port's LEDs in each frame, spread evenly over `period` seconds), if one
/// matches. `led_limit` is the cap on R+G+B per LED: a rainbow is never set
/// brighter than it allows.
pub(super) fn recognise(frames: &[Vec<Rgb>], period: f64, led_limit: u16) -> Option<Builtin> {
    let leds = frames.first()?.len();
    if frames.len() < 2 || leds == 0 || frames.iter().any(|f| f.len() != leds) || period.is_nan() || period <= 0.0 {
        return None;
    }
    breathing(frames, period).or_else(|| rainbow(frames, period, led_limit))
}

/// The speed step for `seconds` per period of `kind`: the nearest estimate, unless
/// even that is more than [`MAX_SPEED_RATIO`] off.
pub(super) fn step(kind: Kind, seconds: f64) -> Option<usize> {
    let (i, off) = kind
        .steps()
        .iter()
        .map(|&s| (seconds / s).ln().abs())
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    (off <= MAX_SPEED_RATIO.ln()).then_some(i)
}

/// R+G+B of a frame.
fn energy(frame: &[Rgb]) -> f64 {
    frame.iter().map(|c| f64::from(c.channel_sum())).sum()
}

/// `values[x]` for a fractional, wrapping `x`, between its neighbours.
fn at(values: &[f64], x: f64) -> f64 {
    let n = values.len() as f64;
    let x = x.rem_euclid(n);
    let i = x.floor() as usize % values.len();
    let f = x - x.floor();
    values[i] * (1.0 - f) + values[(i + 1) % values.len()] * f
}

/// One picture breathing: each frame the brightest one scaled by its brightness.
fn breathing(frames: &[Vec<Rgb>], period: f64) -> Option<Builtin> {
    let n = frames.len();
    let e: Vec<f64> = frames.iter().map(|f| energy(f)).collect();
    let (top_i, top) = e.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1))?;
    if top / (frames[0].len() as f64) < MIN_ENERGY {
        return None;
    }
    let base = &frames[top_i];
    let k: Vec<f64> = e.iter().map(|&v| v / top).collect();
    let fits = |c: u8, b: u8, k: f64| {
        let b = f64::from(b);
        (f64::from(c) - b * k).abs() <= BREATH_SLACK + BREATH_SLACK_SHARE * b
    };
    for (frame, &k) in frames.iter().zip(&k) {
        if !frame.iter().zip(base).all(|(c, b)| fits(c.r, b.r, k) && fits(c.g, b.g, k) && fits(c.b, b.b, k)) {
            return None;
        }
    }
    let lowest = k.iter().copied().fold(1.0, f64::min);
    if lowest > BREATH_DEEPEST {
        return None;
    }
    // Breaths in the cycle: rises through the middle.
    let mid = (1.0 + lowest) / 2.0;
    let breaths = (0..n).filter(|&t| k[(t + n - 1) % n] < mid && k[t] >= mid).count();
    if breaths == 0 {
        return None;
    }
    let per = n as f64 / breaths as f64;
    if per < MIN_FRAMES_PER_BREATH {
        return None;
    }
    // Every breath alike, and smooth (a blink isn't a breath): a fade of `per`
    // frames moves at most about π / per a frame; colour curves may steepen it.
    if (0..n).any(|t| (k[t] - at(&k, t as f64 + per)).abs() > BREATH_ALIKE) {
        return None;
    }
    let steepest = (0..n).map(|t| (k[(t + 1) % n] - k[t]).abs()).fold(0.0, f64::max);
    if steepest > 4.0 * std::f64::consts::PI / per + 0.05 {
        return None;
    }
    let breath = period / breaths as f64;
    Some(Builtin {
        kind: Kind::Breathing,
        speed: step(Kind::Breathing, breath)?,
        direction: 0x00,
        // The colours carry the brightness.
        brightness: 0x00,
        colors: base.clone(),
        period: breath,
    })
}

/// Hue in degrees, saturation and value (0-255) of a colour.
fn hsv(c: Rgb) -> (f64, f64, u8) {
    let (r, g, b) = (f64::from(c.r), f64::from(c.g), f64::from(c.b));
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let s = if max > 0.0 { d / max } else { 0.0 };
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h.rem_euclid(360.0), s, max as u8)
}

/// `degrees` brought into -180..180.
fn turn(degrees: f64) -> f64 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

/// Fully saturated colours at a steady brightness, all going round the wheel at
/// one even pace.
fn rainbow(frames: &[Vec<Rgb>], period: f64, led_limit: u16) -> Option<Builtin> {
    let n = frames.len();
    let mut hues: Vec<Vec<f64>> = Vec::with_capacity(n);
    let (mut lo, mut hi, mut sum, mut count) = (u8::MAX, 0u8, 0.0, 0.0);
    for frame in frames {
        let mut row = Vec::with_capacity(frame.len());
        for &c in frame {
            let (h, s, v) = hsv(c);
            if v < MIN_VALUE || s < MIN_SATURATION {
                return None;
            }
            lo = lo.min(v);
            hi = hi.max(v);
            sum += f64::from(v);
            count += 1.0;
            row.push(h);
        }
        hues.push(row);
    }
    if f64::from(lo) < STEADY_VALUE * f64::from(hi) {
        return None;
    }
    let steps: Vec<f64> = (0..n)
        .flat_map(|t| {
            let (a, b) = (&hues[t], &hues[(t + 1) % n]);
            a.iter().zip(b).map(|(x, y)| turn(y - x)).collect::<Vec<_>>()
        })
        .collect();
    let mean = steps.iter().sum::<f64>() / steps.len() as f64;
    if mean.abs() < 0.05 || steps.iter().any(|d| (d - mean).abs() > HUE_SLACK + HUE_SLACK_SHARE * mean.abs()) {
        return None;
    }
    let rounds = mean * n as f64 / 360.0;
    if rounds.round() == 0.0 || (rounds - rounds.round()).abs() > 0.1 {
        return None;
    }
    let round = period / rounds.round().abs();
    let first = &hues[0];
    let spread = first.iter().map(|h| turn(h - first[0]).abs()).fold(0.0, f64::max);
    let kind = if spread < MORPH_SPREAD { Kind::RainbowMorph } else { Kind::Rainbow };
    // As bright as the frames, never above the per-LED cap: a mix of two full
    // channels is the brightest the wheel gets (R+G+B = 510 at 100 %).
    let target = (sum / count / 255.0 + 0.02).min(f64::from(led_limit) / 510.0);
    let brightness = LEVELS.iter().find(|l| l.0 <= target)?.1;
    Some(Builtin {
        kind,
        speed: step(kind, round)?,
        direction: if mean > 0.0 { 0x00 } else { 0x01 },
        brightness,
        colors: Vec::new(),
        period: round,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use candela_core::Color;

    /// `n` frames of a breath of `color` over `leds` LEDs, `breaths` times, the
    /// brightness `min` to full (Candela's cosine breath).
    pub(in super::super) fn breath(color: Rgb, leds: usize, n: usize, breaths: usize, min: f64) -> Vec<Vec<Rgb>> {
        (0..n)
            .map(|t| {
                let phase = (t * breaths) as f64 / n as f64;
                let k = min + (1.0 - min) * (0.5 - 0.5 * (std::f64::consts::TAU * phase).cos());
                vec![color.scaled(k as f32); leds]
            })
            .collect()
    }

    /// `n` frames of a rainbow over `leds` LEDs going `rounds` times round the
    /// wheel, the colours `spread` degrees apart along them, at value `v`.
    pub(in super::super) fn wheel(leds: usize, n: usize, rounds: f64, spread: f64, v: f32) -> Vec<Vec<Rgb>> {
        (0..n)
            .map(|t| {
                (0..leds)
                    .map(|i| {
                        let h = rounds * 360.0 * t as f64 / n as f64 + spread * i as f64 / leds as f64;
                        Color::from_hsv(h.rem_euclid(360.0) as f32, 1.0, v).to_rgb8()
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_breath_of_one_colour_is_the_hubs_breathing() {
        let frames = breath(Rgb::new(0, 160, 255), 24, 120, 1, 0.0);
        let b = recognise(&frames, 4.0, 460).unwrap();
        assert_eq!((b.kind, b.speed, b.brightness), (Kind::Breathing, 2, 0x00), "4 s: the normal speed");
        assert_eq!(b.colors, vec![Rgb::new(0, 160, 255); 24], "at its brightest");
        assert_eq!(b.period, 4.0);
        // Two breaths in a cycle of 4 s: 2 s each, the fastest.
        let b = recognise(&breath(Rgb::new(255, 0, 0), 8, 120, 2, 0.05), 4.0, 460).unwrap();
        assert_eq!((b.speed, b.period), (4, 2.0));
        // Each LED its own colour, breathing together.
        let mut frames = breath(Rgb::new(200, 100, 0), 8, 90, 1, 0.0);
        for (t, f) in frames.iter_mut().enumerate() {
            let k = breath(Rgb::new(0, 0, 250), 1, 90, 1, 0.0)[t][0];
            f[3] = k;
        }
        let b = recognise(&frames, 6.0, 460).unwrap();
        assert_eq!((b.kind, b.speed, b.colors[3]), (Kind::Breathing, 1, Rgb::new(0, 0, 250)));
    }

    #[test]
    fn what_isnt_a_breath_stays_live() {
        // Still.
        assert_eq!(recognise(&vec![vec![Rgb::new(9, 9, 9); 8]; 30], 2.0, 460), None);
        // Dark.
        assert_eq!(recognise(&vec![vec![Rgb::BLACK; 8]; 30], 2.0, 460), None);
        // Not deep enough: the hub's breaths go dark.
        assert_eq!(recognise(&breath(Rgb::new(0, 160, 255), 8, 120, 1, 0.6), 4.0, 460), None);
        // A blink.
        let blink: Vec<Vec<Rgb>> =
            (0..120).map(|t| vec![if t < 60 { Rgb::new(255, 0, 0) } else { Rgb::BLACK }; 8]).collect();
        assert_eq!(recognise(&blink, 4.0, 460), None);
        // Two colours taking turns, a breath each.
        let mut turns = breath(Rgb::new(255, 0, 0), 8, 60, 1, 0.0);
        turns.extend(breath(Rgb::new(0, 0, 255), 8, 60, 1, 0.0));
        assert_eq!(recognise(&turns, 8.0, 460), None);
        // Half the ring breathing, half the other way round.
        let mut split = breath(Rgb::new(255, 0, 0), 8, 120, 1, 0.0);
        for (t, f) in split.iter_mut().enumerate() {
            f[4] = breath(Rgb::new(255, 0, 0), 1, 120, 1, 0.0)[(t + 60) % 120][0];
        }
        assert_eq!(recognise(&split, 4.0, 460), None);
        // Far slower than the slowest step.
        assert_eq!(recognise(&breath(Rgb::new(0, 160, 255), 8, 600, 1, 0.0), 20.0, 460), None);
    }

    #[test]
    fn colours_going_round_the_wheel_are_its_rainbows() {
        // Spread along the port: the rainbow, at 75 % (the cap keeps it under 460).
        let b = recognise(&wheel(24, 240, 1.0, 360.0, 1.0), 8.0, 460).unwrap();
        assert_eq!((b.kind, b.speed, b.direction, b.brightness), (Kind::Rainbow, 2, 0x00, 0x01));
        assert!(b.colors.is_empty());
        // The other way round, twice in 10 s: 5 s a round, fast.
        let b = recognise(&wheel(24, 300, -2.0, 120.0, 1.0), 10.0, 460).unwrap();
        assert_eq!((b.kind, b.speed, b.direction), (Kind::Rainbow, 3, 0x01));
        // One colour all along: the morph; at half brightness, 50 %.
        let b = recognise(&wheel(8, 360, 1.0, 0.0, 0.5), 12.0, 460).unwrap();
        assert_eq!((b.kind, b.speed, b.brightness), (Kind::RainbowMorph, 1, 0x02));
        // A low per-LED cap: never brighter than it.
        let b = recognise(&wheel(8, 360, 1.0, 0.0, 1.0), 12.0, 260).unwrap();
        assert_eq!(b.brightness, 0x02);
        assert_eq!(recognise(&wheel(8, 360, 1.0, 0.0, 1.0), 12.0, 120), None, "under 25 %: live");
        // Pale colours, or a wheel too fast for the hub.
        let mut pale = wheel(8, 240, 1.0, 360.0, 1.0);
        pale.iter_mut().flatten().for_each(|c| *c = Rgb::new(c.r.max(120), c.g.max(120), c.b.max(120)));
        assert_eq!(recognise(&pale, 8.0, 460), None);
        assert_eq!(recognise(&wheel(8, 60, 2.0, 0.0, 1.0), 2.0, 460), None);
    }

    #[test]
    fn the_nearest_speed_step_within_a_factor_of_two() {
        assert_eq!(step(Kind::Breathing, 4.0), Some(2));
        assert_eq!(step(Kind::Breathing, 7.5), Some(0));
        assert_eq!(step(Kind::Breathing, 1.0), Some(4));
        assert_eq!(step(Kind::Breathing, 0.9), None);
        assert_eq!(step(Kind::Breathing, 17.0), None);
        assert_eq!(step(Kind::Rainbow, 9.5), Some(2), "nearer 8 than 12, as a ratio");
        assert_eq!(step(Kind::Rainbow, 11.0), Some(1));
    }

    #[test]
    fn rounding_steps_are_the_same_setting() {
        let a = recognise(&breath(Rgb::new(0, 160, 255), 8, 120, 1, 0.0), 4.0, 460).unwrap();
        let mut b = a.clone();
        b.colors[2] = Rgb::new(2, 158, 255);
        assert!(a.same(&b));
        b.colors[2] = Rgb::new(0, 120, 255);
        assert!(!a.same(&b));
        let c = Builtin { speed: 3, ..a.clone() };
        assert!(!a.same(&c));
    }
}

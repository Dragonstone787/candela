//! Corsair: the iCUE LS100 smart lighting strips and Dominator Titanium DDR5.
//!
//! Sources are in the research note `corsair.md` (Corsair's quick-start guide,
//! manuals and help centre, reviews, the Apache-2.0 Corsair Lighting Protocol, and
//! GPL projects as facts only).

use super::catalog::{DOMINATOR_TITANIUM, DOMINATOR_TITANIUM_BAR, LS100};
use super::drawing::{LedSpec, Model, ModelBuilder, PathRole, ProductModel, ZoneSpec};
use super::svg::Path;
use crate::device::{DeviceError, DeviceOption, DeviceResult, OPTION_GROUP_LAYOUT, Setup};
use crate::screen::{Edge, EdgeMapEntry};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// iCUE LS100: up to two lighting channels of chained strips, usually around one or
/// two monitors, with no way to detect what is attached.
///
/// The setup mirrors iCUE's "Setup Lighting Channel" per channel: no device, single
/// monitor (L 250, T 450, R 250, B 450 mm: 84 LEDs), ultrawide (four 450 and two
/// 250 mm strips: 138 LEDs), dual monitor (six strips over two monitors: 138 LEDs)
/// or a custom chain of strips, plus the monitor size and the direction. iCUE's two
/// directions both start at a bottom corner going up a side strip, as seen from the
/// front: clockwise from the bottom-left, counter-clockwise from the bottom-right
/// [src: the starter kit's guide converted to the front view, iCUE screenshots, the
/// Corsair Lighting Protocol author's notes]. Strips are 250, 350, 450 and 1400 mm
/// with 15, 21, 27 and 84 LEDs, 60 per metre; a channel takes 138 LEDs and the
/// controller 192 [src: Corsair]. Where each LED sits follows research §6.2: the
/// strips of an edge are centred on it end to end (no gap between them, a guess),
/// each LED at the middle of its 16.67 mm pitch.
pub mod ls100 {
    use super::*;

    pub const SETUP_KIND: &str = "monitor_backlight";
    /// Strip lengths Corsair sells, in millimetres.
    pub const STRIP_LENGTHS: [u32; 4] = [250, 350, 450, 1400];
    /// Distance between LEDs: 1400 mm / 84 LEDs (derived; Corsair gives no pitch).
    pub const PITCH_MM: f32 = 1400.0 / 84.0;
    pub const CHANNELS: usize = 2;
    /// Most LEDs on one channel and on the controller [src: Corsair].
    pub const CHANNEL_LEDS: usize = 138;
    pub const TOTAL_LEDS: usize = 192;
    /// Most strips iCUE allows on one channel [src: LanOC].
    pub const MAX_STRIPS: usize = 8;
    /// The zones, named as iCUE names the channels.
    pub const CHANNEL_NAMES: [&str; CHANNELS] = ["Lighting Channel 1", "Lighting Channel 2"];

    /// Drawing: how far outside the monitor edge a strip's centre line is drawn (the
    /// strips are behind the monitor, so they are shown just outside it), the
    /// strip's width, the monitor bezel and the gaps.
    const STRIP_OFFSET: f32 = 12.0;
    const STRIP_WIDTH: f32 = 9.0;
    const BEZEL: f32 = 8.0;
    const MONITOR_GAP: f32 = 2.0 * BEZEL + 6.0;
    const CHANNEL_GAP: f32 = 120.0;
    const LOOSE_GAP: f32 = 40.0;
    const MARGIN: f32 = 4.0;

    /// LEDs on a strip of `length_mm`, if Corsair makes it.
    pub fn strip_leds(length_mm: u32) -> Option<usize> {
        match length_mm {
            250 => Some(15),
            350 => Some(21),
            450 => Some(27),
            1400 => Some(84),
            _ => None,
        }
    }

    /// What a channel drives (iCUE's choices).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Mode {
        None,
        Single,
        Dual,
        Ultrawide,
        Strips,
    }

    /// Which way the chain runs around the monitor, seen from the front.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Direction {
        /// From the bottom-left corner up the left side (iCUE's default).
        #[default]
        Clockwise,
        /// From the bottom-right corner up the right side.
        Counterclockwise,
    }

    /// How the screen edge maps onto the strips.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Fit {
        /// Each LED samples the screen where it really is.
        #[default]
        Physical,
        /// Each edge's LEDs spread over the whole edge.
        Stretched,
    }

    /// A monitor by its diagonal and aspect ratio (of the picture).
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Monitor {
        pub diagonal_in: f32,
        pub aspect: [u32; 2],
    }

    impl Default for Monitor {
        fn default() -> Self {
            // The starter kit is "about the right size for a 27in monitor" [src: Hexus].
            Self {
                diagonal_in: 27.0,
                aspect: [16, 9],
            }
        }
    }

    impl Monitor {
        /// Width and height of the picture in millimetres.
        pub fn size_mm(&self) -> [f32; 2] {
            let [a, b] = self.aspect.map(|v| v as f32);
            let d = self.diagonal_in * 25.4;
            let diag = (a * a + b * b).sqrt().max(1e-6);
            [d * a / diag, d * b / diag]
        }
    }

    /// One strip of a chain.
    #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Strip {
        pub length_mm: u32,
        /// The monitor edge it runs along (front view), or `null` for a strip that
        /// isn't on a monitor.
        #[serde(default)]
        pub edge: Option<Edge>,
        /// 0, or 1 for the right-hand monitor of two.
        #[serde(default)]
        pub monitor: u8,
    }

    const fn strip(length_mm: u32, edge: Edge, monitor: u8) -> Strip {
        Strip {
            length_mm,
            edge: Some(edge),
            monitor,
        }
    }

    /// One channel's setup.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Channel {
        pub mode: Mode,
        #[serde(default)]
        pub monitor: Monitor,
        #[serde(default)]
        pub direction: Direction,
        /// The chain, in order: the user's for `strips`, derived for the presets.
        #[serde(default)]
        pub strips: Vec<Strip>,
    }

    impl Channel {
        pub fn new(mode: Mode, monitor: Monitor) -> Self {
            let mut c = Self {
                mode,
                monitor,
                direction: Direction::Clockwise,
                strips: Vec::new(),
            };
            c.derive();
            c
        }

        /// Fills `strips` from the preset (a no-op for `strips`).
        fn derive(&mut self) {
            use Direction::*;
            use Edge::*;
            let s = |l, e| strip(l, e, 0);
            self.strips = match (self.mode, self.direction) {
                (Mode::None, _) => Vec::new(),
                (Mode::Strips, _) => return,
                (Mode::Single, Clockwise) => vec![s(250, Left), s(450, Top), s(250, Right), s(450, Bottom)],
                (Mode::Single, Counterclockwise) => {
                    vec![s(250, Right), s(450, Top), s(250, Left), s(450, Bottom)]
                }
                (Mode::Ultrawide, Clockwise) => vec![
                    s(250, Left),
                    s(450, Top),
                    s(450, Top),
                    s(250, Right),
                    s(450, Bottom),
                    s(450, Bottom),
                ],
                (Mode::Ultrawide, Counterclockwise) => vec![
                    s(250, Right),
                    s(450, Top),
                    s(450, Top),
                    s(250, Left),
                    s(450, Bottom),
                    s(450, Bottom),
                ],
                // Two monitors, no strips on the inner edges [src: the guide's drawing].
                (Mode::Dual, Clockwise) => vec![
                    strip(250, Left, 0),
                    strip(450, Top, 0),
                    strip(450, Top, 1),
                    strip(250, Right, 1),
                    strip(450, Bottom, 1),
                    strip(450, Bottom, 0),
                ],
                (Mode::Dual, Counterclockwise) => vec![
                    strip(250, Right, 1),
                    strip(450, Top, 1),
                    strip(450, Top, 0),
                    strip(250, Left, 0),
                    strip(450, Bottom, 0),
                    strip(450, Bottom, 1),
                ],
            };
        }

        /// LEDs on the channel.
        pub fn leds(&self) -> usize {
            self.strips.iter().filter_map(|s| strip_leds(s.length_mm)).sum()
        }

        /// How many monitors the channel's strips go around (0 without any on an edge).
        pub fn monitors(&self) -> usize {
            if !self.strips.iter().any(|s| s.edge.is_some()) {
                0
            } else if self.mode == Mode::Dual || self.strips.iter().any(|s| s.edge.is_some() && s.monitor > 0) {
                2
            } else {
                1
            }
        }
    }

    /// The whole setup: what `GET/PUT /api/devices/{id}/setup` carries.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct Ls100Setup {
        pub channels: Vec<Channel>,
        #[serde(default)]
        pub fit: Fit,
    }

    impl Default for Ls100Setup {
        /// iCUE's default: a single monitor on Lighting Channel 1, nothing on 2.
        fn default() -> Self {
            Self {
                channels: vec![
                    Channel::new(Mode::Single, Monitor::default()),
                    Channel::new(Mode::None, Monitor::default()),
                ],
                fit: Fit::Physical,
            }
        }
    }

    impl Ls100Setup {
        /// Parses and checks a setup: presets get their strips, limits are enforced.
        /// The error says what is wrong, for the user.
        pub fn parse(value: &Value) -> Result<Self, String> {
            let mut setup: Ls100Setup =
                serde_json::from_value(value.clone()).map_err(|e| format!("invalid setup: {e}"))?;
            if setup.channels.len() > CHANNELS {
                return Err(format!("the LS100 has {CHANNELS} channels"));
            }
            while setup.channels.len() < CHANNELS {
                setup.channels.push(Channel::new(Mode::None, Monitor::default()));
            }
            let mut total = 0;
            for (i, c) in setup.channels.iter_mut().enumerate() {
                let name = CHANNEL_NAMES[i];
                let m = c.monitor;
                if !(m.diagonal_in.is_finite() && (10.0..=100.0).contains(&m.diagonal_in)) {
                    return Err(format!("{name}: the monitor diagonal must be 10 to 100 inches"));
                }
                if m.aspect.iter().any(|v| !(1..=100).contains(v)) {
                    return Err(format!("{name}: the aspect ratio must be two numbers from 1 to 100"));
                }
                c.derive();
                if c.mode == Mode::Strips && c.strips.len() > MAX_STRIPS {
                    return Err(format!("{name}: at most {MAX_STRIPS} strips per channel"));
                }
                for s in &c.strips {
                    if strip_leds(s.length_mm).is_none() {
                        return Err(format!(
                            "{name}: strips are 250, 350, 450 or 1400 mm long, not {} mm",
                            s.length_mm
                        ));
                    }
                    if s.monitor > 1 {
                        return Err(format!("{name}: a strip's monitor is 0 or 1"));
                    }
                }
                let leds = c.leds();
                if leds > CHANNEL_LEDS {
                    return Err(format!("{name}: {leds} LEDs, but a channel takes at most {CHANNEL_LEDS}"));
                }
                total += leds;
            }
            if total > TOTAL_LEDS {
                return Err(format!(
                    "{total} LEDs in all, but the controller takes at most {TOTAL_LEDS}"
                ));
            }
            Ok(setup)
        }

        pub fn to_value(&self) -> Value {
            serde_json::to_value(self).unwrap_or(Value::Null)
        }

        /// LEDs per channel.
        pub fn leds(&self) -> Vec<usize> {
            self.channels.iter().map(Channel::leds).collect()
        }

        /// What looks wrong but is allowed: an edge with more strip than edge.
        pub fn warnings(&self) -> Vec<String> {
            let mut out = Vec::new();
            for (ci, c) in self.channels.iter().enumerate() {
                let [w, h] = c.monitor.size_mm();
                for monitor in 0..2u8 {
                    for edge in [Edge::Top, Edge::Right, Edge::Bottom, Edge::Left] {
                        let total: u32 = c
                            .strips
                            .iter()
                            .filter(|s| s.edge == Some(edge) && s.monitor == monitor)
                            .map(|s| s.length_mm)
                            .sum();
                        let len = if matches!(edge, Edge::Top | Edge::Bottom) { w } else { h };
                        // The strips go on the back of the monitor, which is wider
                        // than its picture by the bezels (assumed 8 mm each side).
                        if total as f32 > len + 2.0 * BEZEL {
                            out.push(format!(
                                "{}: {total} mm of strips on the {}{} edge, which is {len:.0} mm long",
                                CHANNEL_NAMES[ci],
                                if c.monitors() > 1 { ["left monitor's ", "right monitor's "][usize::from(monitor.min(1))] } else { "" },
                                edge_name(edge),
                            ));
                        }
                    }
                }
            }
            out
        }

        /// Limits and choices for an editor.
        pub fn limits() -> Value {
            json!({
                "channels": CHANNEL_NAMES,
                "channel_leds": CHANNEL_LEDS,
                "total_leds": TOTAL_LEDS,
                "max_strips": MAX_STRIPS,
                "strip_lengths_mm": STRIP_LENGTHS,
                "leds_per_m": 60,
                "modes": ["none", "single", "dual", "ultrawide", "strips"],
                "directions": ["clockwise", "counterclockwise"],
                "fits": ["physical", "stretched"],
                "edges": ["top", "right", "bottom", "left"],
                "diagonal_in": [10, 100],
                "aspects": [[16, 9], [16, 10], [21, 9], [43, 18], [32, 9]],
            })
        }
    }

    fn edge_name(e: Edge) -> &'static str {
        match e {
            Edge::Top => "top",
            Edge::Right => "right",
            Edge::Bottom => "bottom",
            Edge::Left => "left",
        }
    }

    /// Whether the chain runs towards larger `u` along `edge` (`u` runs left to
    /// right on the top and bottom, top to bottom on the sides).
    fn forward(edge: Edge, direction: Direction) -> bool {
        let cw = matches!(edge, Edge::Top | Edge::Right);
        cw == (direction == Direction::Clockwise)
    }

    /// One strip placed on a channel, in the channel's own frame (the left monitor's
    /// picture has its top-left corner at the origin).
    #[derive(Clone, Debug)]
    struct Placed {
        strip: Strip,
        /// Index of its first LED in the channel.
        first: usize,
        /// Each LED's position along its edge, `u` (unclamped; strips may overhang).
        u: Vec<f32>,
        /// Each LED's centre in millimetres.
        points: Vec<[f32; 2]>,
        /// The strip's outline: `[x, y, w, h]` in millimetres.
        rect: [f32; 4],
    }

    /// A channel's strips placed around its monitors (or in a row when not on any).
    struct Layout {
        placed: Vec<Placed>,
        /// Each monitor's picture: `[x, y, w, h]`.
        monitors: Vec<[f32; 4]>,
        /// Bounding box of everything: `[x0, y0, x1, y1]`.
        bounds: [f32; 4],
    }

    fn layout(c: &Channel) -> Layout {
        let [w, h] = c.monitor.size_mm();
        let count = c.monitors();
        let monitors: Vec<[f32; 4]> = (0..count)
            .map(|m| [m as f32 * (w + MONITOR_GAP), 0.0, w, h])
            .collect();
        let mut placed = Vec::with_capacity(c.strips.len());
        let mut first = 0;
        let mut loose_x = 0.0;
        let loose_y = if count > 0 { h + 2.0 * STRIP_OFFSET + LOOSE_GAP } else { 0.0 };
        for (j, s) in c.strips.iter().enumerate() {
            let n = strip_leds(s.length_mm).unwrap_or(0);
            let len = s.length_mm as f32;
            let (u, points, rect) = match s.edge.filter(|_| count > 0) {
                Some(edge) => {
                    let [mx, my, mw, mh] = monitors[usize::from(s.monitor).min(count - 1)];
                    let horizontal = matches!(edge, Edge::Top | Edge::Bottom);
                    let e_len = if horizontal { mw } else { mh };
                    let same = |o: &Strip| o.edge == Some(edge) && o.monitor == s.monitor;
                    let total: f32 = c.strips.iter().filter(|o| same(o)).map(|o| o.length_mm as f32).sum();
                    let before: f32 = c.strips[..j].iter().filter(|o| same(o)).map(|o| o.length_mm as f32).sum();
                    let fwd = forward(edge, c.direction);
                    let s0 = if fwd { (e_len - total) / 2.0 } else { (e_len + total) / 2.0 };
                    let sign = if fwd { 1.0 } else { -1.0 };
                    let along: Vec<f32> = (0..n)
                        .map(|k| s0 + sign * (before + (k as f32 + 0.5) * PITCH_MM))
                        .collect();
                    // Drawn, strips longer than their edge (the ultrawide preset's
                    // 900 mm on a 34″'s 797 mm) are fitted to it, so they don't stick
                    // out past the corners; `u` keeps where they really reach.
                    let squeeze = if total > e_len { e_len / total } else { 1.0 };
                    let fit = |a: f32| e_len / 2.0 + (a - e_len / 2.0) * squeeze;
                    let drawn: Vec<f32> = along.iter().map(|&a| fit(a)).collect();
                    let (a0, a1) = (fit(s0 + sign * before), fit(s0 + sign * (before + len)));
                    let (lo, hi) = (a0.min(a1), a0.max(a1));
                    let point = |a: f32| match edge {
                        Edge::Top => [mx + a, my - STRIP_OFFSET],
                        Edge::Bottom => [mx + a, my + mh + STRIP_OFFSET],
                        Edge::Left => [mx - STRIP_OFFSET, my + a],
                        Edge::Right => [mx + mw + STRIP_OFFSET, my + a],
                    };
                    let [cx, cy] = point(lo);
                    let rect = if horizontal {
                        [cx, cy - STRIP_WIDTH / 2.0, hi - lo, STRIP_WIDTH]
                    } else {
                        [cx - STRIP_WIDTH / 2.0, cy, STRIP_WIDTH, hi - lo]
                    };
                    (
                        along.iter().map(|a| a / e_len).collect(),
                        drawn.iter().map(|&a| point(a)).collect(),
                        rect,
                    )
                }
                None => {
                    let x = loose_x;
                    loose_x += len + LOOSE_GAP;
                    let points = (0..n).map(|k| [x + (k as f32 + 0.5) * PITCH_MM, loose_y]).collect();
                    (Vec::new(), points, [x, loose_y - STRIP_WIDTH / 2.0, len, STRIP_WIDTH])
                }
            };
            placed.push(Placed {
                strip: *s,
                first,
                u,
                points,
                rect,
            });
            first += n;
        }
        let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut grow = |[x, y, w, h]: [f32; 4]| {
            bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x + w), bounds[3].max(y + h)];
        };
        for &[x, y, w, h] in &monitors {
            grow([x - BEZEL, y - BEZEL, w + 2.0 * BEZEL, h + 2.0 * BEZEL]);
        }
        for p in &placed {
            grow(p.rect);
        }
        if bounds[0] > bounds[2] {
            bounds = [0.0, 0.0, 0.0, 0.0];
        }
        Layout {
            placed,
            monitors,
            bounds,
        }
    }

    /// The LS100's geometry: both channels' strips, each channel's monitors drawn
    /// left to right.
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Ls100 {
        pub setup: Ls100Setup,
    }

    /// One monitor's edge map (one screen-ambience layer per monitor).
    #[derive(Clone, Debug, PartialEq, Serialize)]
    pub struct MonitorMap {
        /// Zone (channel) index.
        pub channel: usize,
        /// 0, or 1 for the right-hand monitor of a dual setup.
        pub monitor: usize,
        pub name: String,
        pub map: Vec<EdgeMapEntry>,
    }

    /// The screen-ambience edge maps of a setup.
    #[derive(Clone, Debug, PartialEq, Serialize)]
    pub struct EdgeMaps {
        /// Every strip on a monitor edge, for a single monitor's layer.
        pub map: Vec<EdgeMapEntry>,
        /// The same entries, per monitor.
        pub monitors: Vec<MonitorMap>,
    }

    impl Ls100 {
        pub fn new(setup: Ls100Setup) -> Self {
            Self { setup }
        }

        /// The screen-ambience entries for device `device`: one per strip on a
        /// monitor edge, front view, with `start` and `end` the first and last LED's
        /// position along the edge (`fit` decides how).
        pub fn edge_maps(&self, device: &str) -> EdgeMaps {
            let mut out = EdgeMaps {
                map: Vec::new(),
                monitors: Vec::new(),
            };
            for (ci, c) in self.setup.channels.iter().enumerate() {
                let lay = layout(c);
                for m in 0..lay.monitors.len() {
                    let mut entries = Vec::new();
                    for p in lay.placed.iter().filter(|p| usize::from(p.strip.monitor).min(lay.monitors.len() - 1) == m) {
                        let Some(edge) = p.strip.edge else { continue };
                        if p.u.is_empty() {
                            continue;
                        }
                        let (start, end) = match self.setup.fit {
                            Fit::Physical => (
                                p.u[0].clamp(0.0, 1.0),
                                p.u[p.u.len() - 1].clamp(0.0, 1.0),
                            ),
                            Fit::Stretched => {
                                // The edge's LEDs in chain order, spread over the edge.
                                let on_edge: Vec<&Placed> = lay
                                    .placed
                                    .iter()
                                    .filter(|o| o.strip.edge == Some(edge) && usize::from(o.strip.monitor).min(lay.monitors.len() - 1) == m)
                                    .collect();
                                let q_total: usize = on_edge.iter().map(|o| o.u.len()).sum();
                                let before: usize = on_edge
                                    .iter()
                                    .take_while(|o| o.first != p.first)
                                    .map(|o| o.u.len())
                                    .sum();
                                let fwd = forward(edge, c.direction);
                                let u = |q: usize| {
                                    let v = (q as f32 + 0.5) / q_total.max(1) as f32;
                                    if fwd { v } else { 1.0 - v }
                                };
                                (u(before), u(before + p.u.len() - 1))
                            }
                        };
                        entries.push(EdgeMapEntry {
                            device: device.to_string(),
                            zone: ci as u32,
                            first: p.first as u32,
                            count: Some(p.u.len() as u32),
                            edge,
                            start: (start * 1000.0).round() / 1000.0,
                            end: (end * 1000.0).round() / 1000.0,
                        });
                    }
                    if entries.is_empty() {
                        continue;
                    }
                    out.map.extend(entries.iter().cloned());
                    let name = if lay.monitors.len() > 1 {
                        format!("{} · {} monitor", CHANNEL_NAMES[ci], ["left", "right"][m])
                    } else {
                        CHANNEL_NAMES[ci].to_string()
                    };
                    out.monitors.push(MonitorMap {
                        channel: ci,
                        monitor: m,
                        name,
                        map: entries,
                    });
                }
            }
            out
        }
    }

    impl EdgeMaps {
        /// After the setup changed from `old` to `self`: the screen-ambience layers
        /// of `scene` whose entries for `device` are still those of `old` (its whole
        /// map, or a monitor's, as "Use for screen ambience" puts them in) get the
        /// new ones in their place. Entries changed by hand stay. Whether anything
        /// changed.
        pub fn follow(&self, old: &EdgeMaps, device: &str, scene: &mut crate::scene::SceneSpec) -> bool {
            let pairs: Vec<(&[EdgeMapEntry], &[EdgeMapEntry])> = old
                .monitors
                .iter()
                .zip(&self.monitors)
                .map(|(o, n)| (o.map.as_slice(), n.map.as_slice()))
                .chain([(old.map.as_slice(), self.map.as_slice())])
                .collect();
            let own = scene.devices.values_mut().chain(scene.groups.values_mut());
            let layers = own
                .flat_map(|d| d.layers.iter_mut().chain(d.below.iter_mut()))
                .chain(scene.layers.iter_mut());
            let mut changed = false;
            for layer in layers {
                let crate::effects::EffectSpec::ScreenAmbience(spec) = &mut layer.effect else { continue };
                let mine: Vec<&EdgeMapEntry> = spec.map.iter().filter(|e| e.device == device).collect();
                let Some(&(_, new)) = pairs.iter().find(|(o, _)| same_entries(&mine, o)) else { continue };
                if mine.len() == new.len() && mine.iter().zip(new).all(|(a, b)| *a == b) {
                    continue;
                }
                let at = spec.map.iter().position(|e| e.device == device).unwrap_or(0);
                spec.map.retain(|e| e.device != device);
                spec.map.splice(at..at, new.iter().cloned());
                changed = true;
            }
            changed
        }
    }

    /// The same entries in the same order. Positions were rounded to three places
    /// on their way through the website.
    fn same_entries(a: &[&EdgeMapEntry], b: &[EdgeMapEntry]) -> bool {
        let near = |x: f32, y: f32| (x - y).abs() < 0.0006;
        !a.is_empty()
            && a.len() == b.len()
            && a.iter().zip(b).all(|(a, b)| {
                (a.zone, a.first, a.count, a.edge) == (b.zone, b.first, b.count, b.edge)
                    && near(a.start, b.start)
                    && near(a.end, b.end)
            })
    }

    fn variant(setup: &Ls100Setup) -> String {
        let parts: Vec<String> = setup
            .channels
            .iter()
            .filter(|c| c.mode != Mode::None)
            .map(|c| {
                let diag = format!("{}″ {}:{}", c.monitor.diagonal_in, c.monitor.aspect[0], c.monitor.aspect[1]);
                match c.mode {
                    Mode::Single => format!("single monitor {diag}"),
                    Mode::Ultrawide => format!("ultrawide {diag}"),
                    Mode::Dual => format!("dual monitors {diag}"),
                    _ => format!("{} strips", c.strips.len()),
                }
            })
            .collect();
        if parts.is_empty() {
            "no strips set up".to_string()
        } else {
            parts.join(" + ")
        }
    }

    impl ProductModel for Ls100 {
        fn model(&self) -> Model {
            let layouts: Vec<Layout> = self.setup.channels.iter().map(layout).collect();
            // Channels side by side; an empty one takes no room.
            let mut offsets = Vec::with_capacity(layouts.len());
            let mut x = MARGIN;
            let mut height: f32 = 0.0;
            for l in &layouts {
                let [x0, y0, x1, y1] = l.bounds;
                if x1 <= x0 {
                    offsets.push(None);
                    continue;
                }
                if x > MARGIN {
                    x += CHANNEL_GAP;
                }
                offsets.push(Some([x - x0, MARGIN - y0]));
                x += x1 - x0;
                height = height.max(y1 - y0);
            }
            let empty = offsets.iter().all(Option::is_none);
            let [mw, mh] = Monitor::default().size_mm();
            let size = if empty {
                [mw + 2.0 * (BEZEL + MARGIN), mh + 2.0 * (BEZEL + MARGIN)]
            } else {
                [x + MARGIN, height + 2.0 * MARGIN]
            };
            let mut b = ModelBuilder::new(LS100, size);
            b.variant(variant(&self.setup));
            if empty {
                let d = Path::new()
                    .round_rect(MARGIN, MARGIN, mw + 2.0 * BEZEL, mh + 2.0 * BEZEL, 6.0)
                    .build();
                b.path(PathRole::Outline, 1, d);
            }
            for (ci, (c, lay)) in self.setup.channels.iter().zip(&layouts).enumerate() {
                let off = offsets[ci].unwrap_or([0.0, 0.0]);
                let shift = |[px, py]: [f32; 2]| [px + off[0], py + off[1]];
                for &[mx, my, w, h] in &lay.monitors {
                    let [x, y] = shift([mx, my]);
                    let body = Path::new().round_rect(x - BEZEL, y - BEZEL, w + 2.0 * BEZEL, h + 2.0 * BEZEL, 5.0);
                    b.path(PathRole::Body, 1, body.build());
                    b.path(PathRole::Detail, 2, Path::new().rect(x, y, w, h).build());
                }
                let mut leds = Vec::with_capacity(c.leds());
                let mut names = Vec::with_capacity(c.leds());
                for (j, p) in lay.placed.iter().enumerate() {
                    let where_ = match p.strip.edge.filter(|_| !lay.monitors.is_empty()) {
                        Some(e) if lay.monitors.len() > 1 => {
                            format!("{}, {}", ["left monitor", "right monitor"][usize::from(p.strip.monitor.min(1))], edge_name(e))
                        }
                        Some(e) => edge_name(e).to_string(),
                        None => "loose".to_string(),
                    };
                    let horizontal = p.rect[2] >= p.rect[3];
                    for (k, pt) in p.points.iter().enumerate() {
                        let [x, y] = shift(*pt);
                        leds.push(if horizontal {
                            LedSpec::rect(x, y, 10.0, 4.0)
                        } else {
                            LedSpec::rect(x, y, 4.0, 10.0)
                        });
                        names.push(format!("Strip {} ({where_}) · LED {}", j + 1, k + 1));
                    }
                }
                let [bx0, by0, bx1, by1] = lay.bounds;
                let [rx, ry] = shift([bx0, by0]);
                let zone = b.zone(
                    ZoneSpec::new(CHANNEL_NAMES[ci], [rx, ry, bx1 - bx0, by1 - by0], leds).names(names),
                );
                for p in &lay.placed {
                    let [x, y] = shift([p.rect[0], p.rect[1]]);
                    let d = Path::new().round_rect(x, y, p.rect[2], p.rect[3], 2.5).build();
                    b.zone_path(zone, PathRole::Diffuser, 1, d);
                }
            }
            b.build()
        }

        fn setup(&self) -> Option<Setup> {
            Some(Setup {
                kind: SETUP_KIND.to_string(),
                value: self.setup.to_value(),
                limits: Ls100Setup::limits(),
                warnings: self.setup.warnings(),
            })
        }

        fn set_setup(&mut self, value: &Value) -> DeviceResult<()> {
            self.setup = Ls100Setup::parse(value).map_err(DeviceError::Unsupported)?;
            Ok(())
        }
    }
}

/// Dominator Titanium DDR5: 11 individually addressable LEDs along the removable
/// top bar [3 src: Corsair, a teardown, OpenLinkHub]. The module is 135.9 mm long
/// and 7.7 mm thick, 56.75 mm high with the bar and 41.4 mm without [src: Corsair's
/// module dimensions chart]. The bar can be mounted either way round, so which end
/// is LED 1 depends on the stick; the Fin Accessory Kit replaces it with a finned
/// top that has no LEDs. LED spacing isn't published: they are drawn evenly over
/// 0.05–0.95 of the bar [guess].
///
/// The drawing is the stick's top edge, the way it is seen through a case's side
/// window and on the layout over a motherboard's memory slots: 135.9 × 7.7 mm, with
/// the light bar's diffuser along it.
pub mod dominator_titanium {
    use super::*;

    pub const LEDS: usize = 11;
    /// Length of the module, heat spreader included.
    pub const WIDTH: f32 = 135.9;
    /// Thickness of the module: the top edge's width.
    pub const HEIGHT: f32 = 7.7;
    pub const OPT_FITTED: &str = "fitted";
    pub const OPT_REVERSE: &str = "reverse";
    const FITTED_HELP: &str = "Off when a finned top (the Fin Accessory Kit) replaces the RGB \
        light bar: the stick then has no LEDs and Candela sends it nothing.";
    const REVERSE_HELP: &str = "The light bar can be mounted either way round, so which end is \
        LED 1 depends on how it was fitted. Flip this if a walk over the LEDs runs from the \
        wrong end.";

    /// A stick's geometry and physical setup.
    #[derive(Clone, Debug, PartialEq)]
    pub struct DominatorTitanium {
        /// LEDs per frame (11; 12 as an expert fallback in the driver).
        pub leds: usize,
        /// The RGB light bar is on (not a finned top).
        pub fitted: bool,
        /// LED 1 is at the far end (OpenRGB reverses these sticks).
        pub reverse: bool,
    }

    impl Default for DominatorTitanium {
        fn default() -> Self {
            Self {
                leds: LEDS,
                fitted: true,
                reverse: true,
            }
        }
    }

    impl DominatorTitanium {
        /// Draws the stick's top edge upright (LED 1's end at the top) with its left
        /// edge at `x0` of the unturned drawing, turned by `turn`, as zone `name`
        /// (one zone: the light bar), into `b`.
        /// `lit`: false for a stick left to another program, drawn with its bar
        /// but no LEDs of Candela's.
        pub fn draw(&self, b: &mut ModelBuilder, turn: &Turn, x0: f32, name: &str, lit: bool) -> usize {
            let (w, l) = (HEIGHT, WIDTH);
            // The top edge: the bar's end caps, and its diffuser (or the fins).
            b.path(PathRole::Body, 1, turn.round_rect([x0, 0.0, w, l], 1.8));
            b.path(
                PathRole::Detail,
                2,
                turn.lines(&[[[x0 + 1.0, 3.0], [x0 + w - 1.0, 3.0]], [[x0 + 1.0, l - 3.0], [x0 + w - 1.0, l - 3.0]]]),
            );
            let n = if self.fitted && lit { self.leds } else { 0 };
            let leds = (0..n)
                .map(|i| turn.led_rect(x0 + w / 2.0, (0.05 + 0.9 * (i as f32 + 0.5) / n as f32) * l, 3.0, 6.0))
                .collect();
            // The whole edge is the light bar: one zone, so the stick is one piece.
            let zone = b.zone(
                ZoneSpec::new(name, turn.rect([x0, 0.0, w, l]), leds)
                    .product(DOMINATOR_TITANIUM_BAR)
                    .names((1..=n).map(|i| format!("LED {i}")).collect()),
            );
            if self.fitted {
                b.zone_path(zone, PathRole::Diffuser, 1, turn.round_rect([x0 + 1.8, 0.04 * l, w - 3.6, 0.92 * l], 1.4));
            } else {
                let mut fins = Vec::new();
                let mut y = 5.0;
                while y < l - 4.0 {
                    fins.push([[x0 + 1.5, y], [x0 + w - 1.5, y]]);
                    y += 3.0;
                }
                b.path(PathRole::Detail, 2, turn.lines(&fins));
            }
            zone
        }
    }

    impl ProductModel for DominatorTitanium {
        fn model(&self) -> Model {
            // Lying down, LED 1's end on the left: a quarter turn back from upright.
            let turn = Turn::new([HEIGHT, WIDTH], 270);
            let mut b = ModelBuilder::new(DOMINATOR_TITANIUM, turn.size());
            b.variant(if self.fitted {
                format!("light bar · {} LEDs", self.leds)
            } else {
                "finned top, no light bar".to_string()
            });
            self.draw(&mut b, &turn, 0.0, "Light bar", true);
            b.build()
        }

        fn options(&self) -> Vec<DeviceOption> {
            vec![
                DeviceOption::boolean(OPT_FITTED, "Light bar fitted", FITTED_HELP, self.fitted, true)
                    .in_group(OPTION_GROUP_LAYOUT),
                DeviceOption::boolean(OPT_REVERSE, "Light bar turned round", REVERSE_HELP, self.reverse, true)
                    .in_group(OPTION_GROUP_LAYOUT),
            ]
        }

        fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
            let option = self
                .options()
                .into_iter()
                .find(|o| o.key == key)
                .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
            let on = option.check(value)?.as_bool().unwrap_or(true);
            if key == OPT_FITTED {
                self.fitted = on;
            } else {
                self.reverse = on;
            }
            Ok(())
        }
    }
}

/// A drawing turned by a quarter turn or more: maps points and rectangles of the
/// unturned drawing (`size`, millimetres) to the turned one, clockwise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    size: [f32; 2],
    /// 0, 90, 180 or 270 degrees, clockwise.
    degrees: u16,
}

impl Turn {
    pub fn new(size: [f32; 2], degrees: u16) -> Self {
        Self { size, degrees: degrees % 360 / 90 * 90 }
    }

    /// The turned drawing's size.
    pub fn size(&self) -> [f32; 2] {
        let [w, h] = self.size;
        if self.degrees % 180 == 90 { [h, w] } else { [w, h] }
    }

    pub fn pt(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let [w, h] = self.size;
        match self.degrees {
            90 => [h - y, x],
            180 => [w - x, h - y],
            270 => [y, w - x],
            _ => [x, y],
        }
    }

    /// An axis-aligned rectangle `[x, y, w, h]`, turned.
    pub fn rect(&self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        let [a, b] = [self.pt([x, y]), self.pt([x + w, y + h])];
        [a[0].min(b[0]), a[1].min(b[1]), (a[0] - b[0]).abs(), (a[1] - b[1]).abs()]
    }

    pub fn round_rect(&self, r: [f32; 4], radius: f32) -> String {
        let [x, y, w, h] = self.rect(r);
        Path::new().round_rect(x, y, w, h, radius).build()
    }

    pub fn lines(&self, lines: &[[[f32; 2]; 2]]) -> String {
        lines.iter().fold(Path::new(), |p, [a, b]| p.line(self.pt(*a), self.pt(*b))).build()
    }

    /// A rectangular LED centred on `(x, y)`, `w` × `h` unturned.
    pub fn led_rect(&self, x: f32, y: f32, w: f32, h: f32) -> LedSpec {
        let [cx, cy] = self.pt([x, y]);
        if self.degrees % 180 == 90 { LedSpec::rect(cx, cy, h, w) } else { LedSpec::rect(cx, cy, w, h) }
    }
}

/// Every Corsair DDR5 stick on a board as one device ("Memory"), as iCUE shows a
/// kit: a zone per stick, the sticks' top edges drawn upright side by side at the
/// slot pitch of Candela's board drawings (9.5 mm), each in its memory slot, so the
/// drawing lies on a board's slots as it is.
///
/// The setup (`memory_slots`) says how many slots the board has (up to
/// [`MAX_SLOTS`]: AM5 boards have 2 or 4, Threadripper boards 4 or 8, Xeon
/// workstation boards up to 16), which slot each stick is in, and how far the whole
/// drawing is turned (0, 90, 180 or 270 degrees, like turning the DRAM view in
/// iCUE). Zones follow the slots: the stick in the first occupied slot is zone 1. By
/// default sticks take the slots a board manual names for them (two sticks of four
/// slots in the second and fourth, A2 and B2), otherwise the first ones.
pub mod memory {
    use super::dominator_titanium::{self, DominatorTitanium};
    use super::*;
    use crate::products::catalog::MEMORY;

    /// From one stick's top edge to the next.
    pub const PITCH: f32 = 9.5;
    /// Most memory slots a kit can be laid out on.
    pub const MAX_SLOTS: usize = 16;
    pub const SETUP_KIND: &str = "memory_slots";
    /// A stick's option (`s19_lit_by`, in [`crate::OPTION_GROUP_USE`]): who
    /// lights it, Candela ([`LIT_BY_CANDELA`]) or another program
    /// ([`LIT_BY_OTHER`]: Candela sends it nothing, so iCUE or another program can
    /// light it on its own).
    pub const OPT_LIT_BY: &str = "lit_by";
    pub const LIT_BY_CANDELA: &str = "Candela";
    pub const LIT_BY_OTHER: &str = "Another program";
    const TURNS: [u16; 4] = [0, 90, 180, 270];

    /// One stick as drawn.
    #[derive(Clone, Debug, PartialEq)]
    pub enum Stick {
        /// A Dominator Titanium: its light bar (or finned top).
        Titanium(DominatorTitanium),
        /// Another stick: `leds` LEDs along its top edge.
        Plain { leds: usize },
    }

    impl Stick {
        pub fn leds(&self) -> usize {
            match self {
                Stick::Titanium(t) if t.fitted => t.leds,
                Stick::Titanium(_) => 0,
                Stick::Plain { leds } => *leds,
            }
        }
    }

    /// A stick of the kit.
    #[derive(Clone, Debug, PartialEq)]
    pub struct KitStick {
        /// Stable key, the prefix of its option keys (`"s19"` for the stick at
        /// SMBus address 0x19).
        pub id: String,
        /// Its zone's name.
        pub name: String,
        pub stick: Stick,
        /// Left to another program: drawn, but its zone has no LEDs and Candela
        /// sends it nothing.
        pub left: bool,
    }

    impl KitStick {
        /// The LEDs Candela lights on it: none when it is left to another program.
        pub fn leds(&self) -> usize {
            if self.left { 0 } else { self.stick.leds() }
        }
    }

    /// Where the sticks are: the board's slot count, each stick's slot and the turn.
    #[derive(Clone, Debug, PartialEq)]
    pub struct SlotLayout {
        pub slots: usize,
        /// The 0-based slot of each stick, in the kit's stick order.
        pub at: Vec<usize>,
        /// 0, 90, 180 or 270 degrees, clockwise.
        pub rotation: u16,
    }

    impl SlotLayout {
        /// The default for `n` sticks: 4, 8, 12 or 16 slots; two sticks in the
        /// second and fourth of four slots, one in the second, else the first ones.
        pub fn default_for(n: usize) -> Self {
            let slots = n.div_ceil(4).clamp(1, MAX_SLOTS / 4) * 4;
            let at = match (n, slots) {
                (1, 4) => vec![1],
                (2, 4) => vec![1, 3],
                _ => (0..n).collect(),
            };
            Self { slots, at, rotation: 0 }
        }

        /// Reads a setup value for the sticks `ids`. Sticks it doesn't place take the
        /// free slots from the first; ids of sticks that aren't there are ignored.
        pub fn parse(value: &Value, ids: &[String]) -> Result<Self, String> {
            let obj = value.as_object().ok_or("the memory slots setup must be an object")?;
            let n = ids.len();
            let default = Self::default_for(n);
            let slots = match obj.get("slots") {
                None | Some(Value::Null) => default.slots,
                Some(v) => v.as_u64().filter(|s| (1..=MAX_SLOTS as u64).contains(s)).ok_or_else(|| format!("slots must be 1 to {MAX_SLOTS}"))? as usize,
            };
            if slots < n {
                return Err(format!("{n} sticks don't fit in {slots} slots"));
            }
            let rotation = match obj.get("rotation") {
                None | Some(Value::Null) => 0,
                Some(v) => v.as_u64().and_then(|r| TURNS.iter().copied().find(|t| u64::from(*t) == r)).ok_or("rotation must be 0, 90, 180 or 270")?,
            };
            let placed = match obj.get("sticks") {
                None | Some(Value::Null) => serde_json::Map::new(),
                Some(Value::Object(m)) => m.clone(),
                Some(_) => return Err("sticks must map each stick to its slot".into()),
            };
            let mut at: Vec<Option<usize>> = vec![None; n];
            for (key, slot) in &placed {
                let slot = slot.as_u64().filter(|s| (1..=slots as u64).contains(s)).ok_or_else(|| format!("{key}: the slot must be 1 to {slots}"))? as usize - 1;
                let Some(i) = ids.iter().position(|id| id == key) else { continue };
                if let Some(j) = at.iter().position(|a| *a == Some(slot)) {
                    return Err(format!("{} and {} are both in slot {}", ids[j], ids[i], slot + 1));
                }
                at[i] = Some(slot);
            }
            // Unplaced sticks: their default slot if free, else the first free one.
            for i in 0..n {
                if at[i].is_some() {
                    continue;
                }
                let free = |s: usize| !at.contains(&Some(s));
                let slot = default.at.get(i).copied().filter(|&s| s < slots && free(s)).or_else(|| (0..slots).find(|&s| free(s)));
                at[i] = slot;
            }
            Ok(Self { slots, at: at.into_iter().map(|a| a.unwrap_or(0)).collect(), rotation })
        }

        /// The setup value for the sticks `ids` (1-based slots).
        pub fn to_value(&self, ids: &[String]) -> Value {
            let sticks: serde_json::Map<String, Value> = ids.iter().zip(&self.at).map(|(id, s)| (id.clone(), json!(s + 1))).collect();
            json!({ "slots": self.slots, "rotation": self.rotation, "sticks": sticks })
        }

        /// Stick indices in slot order: the order of the zones and of the LEDs.
        pub fn order(&self) -> Vec<usize> {
            let mut order: Vec<usize> = (0..self.at.len()).collect();
            order.sort_by_key(|&i| self.at[i]);
            order
        }
    }

    /// Checks a setup without its sticks (the device isn't running), keeping the
    /// sticks it names.
    pub fn check(value: &Value) -> Result<Value, String> {
        let ids: Vec<String> = value.get("sticks").and_then(Value::as_object).map(|m| m.keys().cloned().collect()).unwrap_or_default();
        Ok(SlotLayout::parse(value, &ids)?.to_value(&ids))
    }

    /// The sticks, each with its zone name, and where they are.
    #[derive(Clone, Debug, PartialEq)]
    pub struct MemoryKit {
        /// In a fixed order (the driver's address order); zones follow the slots.
        pub sticks: Vec<KitStick>,
        pub layout: SlotLayout,
    }

    impl Default for MemoryKit {
        fn default() -> Self {
            Self::new(Vec::new())
        }
    }

    impl MemoryKit {
        /// The sticks in their default slots.
        pub fn new(sticks: Vec<KitStick>) -> Self {
            let layout = SlotLayout::default_for(sticks.len());
            Self { sticks, layout }
        }

        fn ids(&self) -> Vec<String> {
            self.sticks.iter().map(|s| s.id.clone()).collect()
        }

        /// Stick indices in zone order.
        pub fn order(&self) -> Vec<usize> {
            self.layout.order()
        }

        /// The value of the `memory_slots` setup.
        pub fn setup_value(&self) -> Value {
            self.layout.to_value(&self.ids())
        }

        /// Limits and stick names for an editor.
        pub fn setup_limits(&self) -> Value {
            let sticks: Vec<Value> = self
                .sticks
                .iter()
                .map(|s| json!({ "id": s.id, "name": s.name, "leds": s.leds(), "left": s.left }))
                .collect();
            json!({ "max_slots": MAX_SLOTS, "rotations": TURNS, "sticks": sticks })
        }

        /// Takes a setup value (see [`SlotLayout::parse`]).
        pub fn set_layout(&mut self, value: &Value) -> Result<(), String> {
            self.layout = SlotLayout::parse(value, &self.ids())?;
            Ok(())
        }
    }

    impl ProductModel for MemoryKit {
        fn model(&self) -> Model {
            let (w, l) = (dominator_titanium::HEIGHT, dominator_titanium::WIDTH);
            let slots = self.layout.slots.max(1);
            let turn = Turn::new([(slots - 1) as f32 * PITCH + w, l], self.layout.rotation);
            let mut b = ModelBuilder::new(MEMORY, turn.size());
            let n = self.sticks.len();
            let leds: usize = self.sticks.iter().map(KitStick::leds).sum();
            let left = self.sticks.iter().filter(|s| s.left).count();
            b.variant(format!(
                "{} in {slots} slots · {leds} LEDs{}",
                if n == 1 { "1 stick".to_string() } else { format!("{n} sticks") },
                if left > 0 { format!(" · {left} left to another program") } else { String::new() },
            ));
            // Empty slots, as thin outlines.
            for slot in (0..slots).filter(|s| !self.layout.at.contains(s)) {
                b.path(PathRole::Outline, 2, turn.round_rect([slot as f32 * PITCH + 1.5, 0.0, w - 3.0, l], 1.0));
            }
            for i in self.order() {
                let KitStick { name, stick, left, .. } = &self.sticks[i];
                let x0 = self.layout.at[i] as f32 * PITCH;
                match stick {
                    Stick::Titanium(t) => {
                        t.draw(&mut b, &turn, x0, name, !left);
                    }
                    Stick::Plain { leds } => {
                        let leds = if *left { &0 } else { leds };
                        b.path(PathRole::Body, 1, turn.round_rect([x0, 0.0, w, l], 1.8));
                        let specs = (0..*leds)
                            .map(|k| turn.led_rect(x0 + w / 2.0, (0.05 + 0.9 * (k as f32 + 0.5) / *leds as f32) * l, 3.0, 5.0))
                            .collect();
                        b.zone(
                            ZoneSpec::new(name.clone(), turn.rect([x0, 0.0, w, l]), specs)
                                .names((1..=*leds).map(|k| format!("LED {k}")).collect()),
                        );
                    }
                }
            }
            b.build()
        }

        /// Each Dominator Titanium's options, under its id and name: `s19_fitted`.
        fn options(&self) -> Vec<DeviceOption> {
            self.sticks
                .iter()
                .flat_map(|s| match &s.stick {
                    Stick::Titanium(t) => t
                        .options()
                        .into_iter()
                        .map(|mut o| {
                            o.key = format!("{}_{}", s.id, o.key);
                            o.label = format!("{}: {}", s.name, o.label);
                            o
                        })
                        .collect::<Vec<_>>(),
                    Stick::Plain { .. } => Vec::new(),
                })
                .collect()
        }

        fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
            let no = || DeviceError::Unsupported(format!("no option {key}"));
            let (id, own) = key.split_once('_').ok_or_else(no)?;
            match self.sticks.iter_mut().find(|s| s.id == id).map(|s| &mut s.stick) {
                Some(Stick::Titanium(t)) => t.set_option(own, value),
                _ => Err(no()),
            }
        }

        fn setup(&self) -> Option<Setup> {
            Some(Setup {
                kind: SETUP_KIND.to_string(),
                value: self.setup_value(),
                limits: self.setup_limits(),
                warnings: Vec::new(),
            })
        }

        fn set_setup(&mut self, value: &Value) -> DeviceResult<()> {
            self.set_layout(value).map_err(DeviceError::Unsupported)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::dominator_titanium::DominatorTitanium;
    use super::ls100::*;
    use super::*;
    use crate::products::testing::assert_consistent;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.002
    }

    fn entry(maps: &EdgeMaps, i: usize) -> (u32, u32, Edge, f32, f32) {
        let e = &maps.map[i];
        (e.first, e.count.unwrap(), e.edge, e.start, e.end)
    }

    #[test]
    fn the_starter_kit_goes_clockwise_from_the_bottom_left() {
        let ls = Ls100::default();
        assert_eq!(ls.setup.leds(), [84, 0]);
        let maps = ls.edge_maps("dev");
        // Research §6.2, 27″ 16:9, physical fit.
        let expected = [
            (0, 15, Edge::Left, 0.847, 0.153),
            (15, 27, Edge::Top, 0.138, 0.863),
            (42, 15, Edge::Right, 0.153, 0.847),
            (57, 27, Edge::Bottom, 0.863, 0.138),
        ];
        assert_eq!(maps.map.len(), 4);
        for (i, want) in expected.iter().enumerate() {
            let got = entry(&maps, i);
            assert_eq!((got.0, got.1, got.2), (want.0, want.1, want.2));
            assert!(close(got.3, want.3) && close(got.4, want.4), "{got:?} vs {want:?}");
        }
        assert_eq!(maps.monitors.len(), 1);
        assert_eq!(maps.monitors[0].name, "Lighting Channel 1");
        assert!(maps.map.iter().all(|e| e.device == "dev" && e.zone == 0));

        let m = ls.model();
        assert_consistent(&m);
        assert_eq!(m.zones.len(), 2);
        assert_eq!((m.zones[0].name.as_str(), m.zones[0].led_count), ("Lighting Channel 1", 84));
        assert_eq!(m.zones[1].led_count, 0);
        let leds = &m.drawing.leds;
        // LED 0 is at the bottom of the left strip, LED 14 at its top; then the top.
        assert!(leds[0].y > leds[14].y && (leds[0].x - leds[14].x).abs() < 1e-3);
        assert!(leds[15].y < leds[14].y && leds[41].x > leds[15].x);
        assert!(leds[42].x > leds[41].x && leds[56].y > leds[42].y);
        assert!(leds[83].x < leds[57].x);
        assert_eq!(m.zones[0].led_names[15], "Strip 2 (top) · LED 1");
        assert_eq!(m.drawing.product.variant.as_deref(), Some("single monitor 27″ 16:9"));
        assert_eq!(m.drawing.paths.iter().filter(|p| p.role == PathRole::Diffuser).count(), 4);
    }

    #[test]
    fn counter_clockwise_starts_at_the_bottom_right() {
        let mut setup = Ls100Setup::default();
        setup.channels[0].direction = Direction::Counterclockwise;
        let setup = Ls100Setup::parse(&setup.to_value()).unwrap();
        let maps = Ls100::new(setup).edge_maps("d");
        let expected = [
            (0, 15, Edge::Right, 0.847, 0.153),
            (15, 27, Edge::Top, 0.863, 0.138),
            (42, 15, Edge::Left, 0.153, 0.847),
            (57, 27, Edge::Bottom, 0.138, 0.863),
        ];
        for (i, want) in expected.iter().enumerate() {
            let got = entry(&maps, i);
            assert_eq!((got.0, got.1, got.2), (want.0, want.1, want.2));
            assert!(close(got.3, want.3) && close(got.4, want.4), "{got:?} vs {want:?}");
        }
    }

    #[test]
    fn ambience_layers_follow_a_changed_setup_unless_changed_by_hand() {
        let old = Ls100::default().edge_maps("d");
        let mut turned = Ls100Setup::default();
        turned.channels[0].direction = Direction::Counterclockwise;
        let new = Ls100::new(turned).edge_maps("d");
        let ambience = |map: Vec<EdgeMapEntry>| {
            json!({ "effect": { "type": "screen_ambience", "map": map, "unmapped": "off" } })
        };
        let other = EdgeMapEntry { device: "other".into(), ..old.map[0].clone() };
        let mut by_hand = old.map.clone();
        by_hand[1].start = 0.5;
        let mut linked = old.map.clone();
        linked.insert(0, other.clone());
        let mut scene: crate::scene::SceneSpec = serde_json::from_value(json!({
            "layers": [ambience(linked)],
            "devices": { "d": { "layers": [ambience(old.monitors[0].map.clone()), ambience(by_hand.clone())] } },
        }))
        .unwrap();
        assert!(new.follow(&old, "d", &mut scene));
        let map = |l: &crate::scene::LayerSpec| match &l.effect {
            crate::effects::EffectSpec::ScreenAmbience(s) => s.map.clone(),
            _ => unreachable!(),
        };
        let mut want = new.map.clone();
        want.insert(0, other);
        assert_eq!(map(&scene.layers[0]), want, "another device's entries stay");
        assert_eq!(map(&scene.devices["d"].layers[0]), new.monitors[0].map);
        assert_eq!(map(&scene.devices["d"].layers[1]), by_hand);
        assert!(!new.follow(&old, "d", &mut scene), "nothing left to change");
    }

    #[test]
    fn dual_monitors_split_the_map_per_monitor() {
        let value = json!({ "channels": [ { "mode": "dual", "monitor": { "diagonal_in": 27, "aspect": [16, 9] },
                                            "direction": "clockwise" } ] });
        let setup = Ls100Setup::parse(&value).unwrap();
        assert_eq!(setup.leds(), [138, 0]);
        let ls = Ls100::new(setup);
        let maps = ls.edge_maps("d");
        assert_eq!(maps.monitors.len(), 2);
        // Research §6.3, dual preset on 2 × 27″ 16:9.
        let a: Vec<(u32, Edge)> = maps.monitors[0].map.iter().map(|e| (e.first, e.edge)).collect();
        assert_eq!(a, [(0, Edge::Left), (15, Edge::Top), (111, Edge::Bottom)]);
        let b: Vec<(u32, Edge)> = maps.monitors[1].map.iter().map(|e| (e.first, e.edge)).collect();
        assert_eq!(b, [(42, Edge::Top), (69, Edge::Right), (84, Edge::Bottom)]);
        let top_b = &maps.monitors[1].map[0];
        assert!(close(top_b.start, 0.138) && close(top_b.end, 0.863));
        let bottom_a = &maps.monitors[0].map[2];
        assert!(close(bottom_a.start, 0.863) && close(bottom_a.end, 0.138));
        assert_eq!(maps.monitors[1].name, "Lighting Channel 1 · right monitor");
        let m = ls.model();
        assert_consistent(&m);
        assert_eq!(m.drawing.paths.iter().filter(|p| p.role == PathRole::Body).count(), 2);
    }

    #[test]
    fn the_ultrawide_preset_overhangs_a_34_inch_ultrawide() {
        let value = json!({ "channels": [ { "mode": "ultrawide", "monitor": { "diagonal_in": 34, "aspect": [43, 18] },
                                            "direction": "clockwise" } ], "fit": "physical" });
        let setup = Ls100Setup::parse(&value).unwrap();
        assert_eq!(setup.leds(), [138, 0]);
        let warnings = setup.warnings();
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("900 mm") && warnings[0].contains("top"), "{warnings:?}");
        let ls = Ls100::new(setup);
        let maps = ls.edge_maps("d");
        assert_eq!(maps.map.len(), 6);
        // The two top strips, left one first, clamped to the edge.
        assert_eq!((maps.map[1].edge, maps.map[1].start), (Edge::Top, 0.0));
        assert_eq!((maps.map[2].edge, maps.map[2].end), (Edge::Top, 1.0));
        let m = ls.model();
        assert_consistent(&m);
        // Drawn, the top and bottom strips fit the 797 mm edge instead of sticking out.
        let [w, _] = Monitor { diagonal_in: 34.0, aspect: [43, 18] }.size_mm();
        let xs: Vec<f32> = m.drawing.leds.iter().map(|l| l.x).collect();
        let (lo, hi) = (xs.iter().copied().fold(f32::MAX, f32::min), xs.iter().copied().fold(f32::MIN, f32::max));
        assert!(hi - lo < w + 25.0, "{} mm across for a {w} mm monitor", hi - lo);

        // Stretched: each edge's LEDs spread over the whole edge.
        let mut stretched = ls.setup.clone();
        stretched.fit = Fit::Stretched;
        let maps = Ls100::new(stretched).edge_maps("d");
        let top1 = &maps.map[1];
        assert!(close(top1.start, 0.5 / 54.0) && close(top1.end, 26.5 / 54.0), "{top1:?}");
        let bottom1 = &maps.map[4];
        assert!(close(bottom1.start, 1.0 - 0.5 / 54.0), "{bottom1:?}");
    }

    #[test]
    fn custom_strips_and_limits() {
        // 450 + 350 per long edge fits a 34″ 21:9 (research §6.2).
        let value = json!({ "channels": [ { "mode": "strips", "monitor": { "diagonal_in": 34, "aspect": [43, 18] },
            "direction": "clockwise", "strips": [
                { "length_mm": 250, "edge": "left" }, { "length_mm": 450, "edge": "top" },
                { "length_mm": 350, "edge": "top" }, { "length_mm": 250, "edge": "right" },
                { "length_mm": 450, "edge": "bottom" }, { "length_mm": 350, "edge": "bottom" } ] },
            { "mode": "strips", "direction": "clockwise", "strips": [ { "length_mm": 350, "edge": null } ] } ] });
        let setup = Ls100Setup::parse(&value).unwrap();
        assert_eq!(setup.leds(), [126, 21]);
        assert!(setup.warnings().is_empty());
        let ls = Ls100::new(setup);
        let maps = ls.edge_maps("d");
        assert_eq!(maps.map.len(), 6, "the loose strip is in no map");
        let top = &maps.map[1];
        assert!(top.start > 0.0 && top.start < 0.02, "{top:?}");
        let m = ls.model();
        assert_consistent(&m);
        assert_eq!(m.zones[1].led_count, 21);
        assert!(m.zones[1].led_names[0].contains("loose"));

        let bad = |v: Value| Ls100Setup::parse(&v).unwrap_err();
        let too_many = json!({ "channels": [ { "mode": "strips", "direction": "clockwise",
            "strips": [ { "length_mm": 1400 }, { "length_mm": 450 }, { "length_mm": 450 }, { "length_mm": 250 } ] } ] });
        assert!(bad(too_many).contains("138"), "per channel");
        let total = json!({ "channels": [ { "mode": "dual", "direction": "clockwise" },
                                         { "mode": "single", "direction": "clockwise" } ] });
        assert!(bad(total).contains("192"));
        assert!(bad(json!({ "channels": [ { "mode": "strips", "direction": "clockwise",
            "strips": [ { "length_mm": 300 } ] } ] })).contains("300 mm"));
        assert!(bad(json!({ "channels": [ { "mode": "single", "direction": "clockwise",
            "monitor": { "diagonal_in": 5, "aspect": [16, 9] } } ] })).contains("diagonal"));
        assert!(bad(json!({ "channels": [ { "mode": "sideways", "direction": "clockwise" } ] })).contains("invalid"));
        assert!(bad(json!({ "channels": [ {"mode": "none", "direction": "clockwise"},
            {"mode": "none", "direction": "clockwise"}, {"mode": "none", "direction": "clockwise"} ] })).contains("2 channels"));
        let nine = json!({ "channels": [ { "mode": "strips", "direction": "clockwise",
            "strips": (0..9).map(|_| json!({ "length_mm": 250 })).collect::<Vec<_>>() } ] });
        assert!(bad(nine).contains("at most 8"));
    }

    #[test]
    fn presets_ignore_strips_sent_with_them_and_setups_round_trip() {
        let value = json!({ "channels": [ { "mode": "single", "direction": "clockwise",
            "strips": [ { "length_mm": 1400, "edge": "top" } ] } ] });
        let setup = Ls100Setup::parse(&value).unwrap();
        assert_eq!(setup.channels[0].strips.len(), 4);
        assert_eq!(setup.channels[1].mode, Mode::None);
        // Only the mode is needed: 27″ 16:9, clockwise.
        let bare = Ls100Setup::parse(&json!({ "channels": [ { "mode": "single" } ] })).unwrap();
        assert_eq!(bare, Ls100Setup::default());
        assert_eq!(Ls100Setup::parse(&setup.to_value()).unwrap(), setup);
        let mut ls = Ls100::default();
        let s = ls.setup().unwrap();
        assert_eq!(s.kind, "monitor_backlight");
        assert_eq!(s.limits["channel_leds"], 138);
        assert_eq!(s.value["channels"][0]["mode"], "single");
        assert_eq!(s.value["fit"], "physical");
        assert!(ls.set_setup(&json!({ "channels": "x" })).is_err());
        let none = json!({ "channels": [ { "mode": "none", "direction": "clockwise" } ] });
        ls.set_setup(&none).unwrap();
        let m = ls.model();
        assert_consistent(&m);
        assert_eq!(m.zones.iter().map(|z| z.led_count).sum::<usize>(), 0);
        assert_eq!(m.drawing.product.variant.as_deref(), Some("no strips set up"));
        assert!(ls.edge_maps("d").map.is_empty());
    }

    #[test]
    fn a_titanium_stick_has_eleven_leds_on_its_top_bar() {
        let mut stick = DominatorTitanium::default();
        let m = stick.model();
        assert_consistent(&m);
        // Its top edge, as seen in the case: thin enough to lie on a memory slot.
        assert_eq!(m.drawing.size_mm, [135.9, 7.7]);
        assert_eq!(m.zones[0].name, "Light bar");
        assert_eq!(m.zones[0].led_count, 11);
        assert_eq!(m.drawing.zones[0].rect_mm, [0.0, 0.0, 135.9, 7.7], "the bar is the whole stick");
        let leds = &m.drawing.leds;
        assert!(leds.iter().all(|l| (l.y - 3.85).abs() < 1e-2));
        assert!(leds.windows(2).all(|w| w[1].x > w[0].x));
        assert!((leds[0].x - (0.05 + 0.9 * 0.5 / 11.0) * 135.9).abs() < 0.01);
        let opts = stick.options();
        assert!(opts.iter().all(|o| o.group.as_deref() == Some("layout")));
        stick.set_option("fitted", &json!(false)).unwrap();
        let m = stick.model();
        assert_consistent(&m);
        assert_eq!(m.zones[0].led_count, 0);
        assert_eq!(m.drawing.product.variant.as_deref(), Some("finned top, no light bar"));
        assert!(m.drawing.paths.iter().all(|p| p.role != PathRole::Diffuser));
        stick.set_option("reverse", &json!(false)).unwrap();
        assert!(!stick.reverse);
        assert!(stick.set_option("reverse", &json!(3)).is_err());
        assert!(stick.set_option("glow", &json!(true)).is_err());
    }

    #[test]
    fn a_memory_kit_is_one_device_with_a_zone_per_stick() {
        use super::memory::{KitStick, MemoryKit, PITCH, Stick};
        let bar = |fitted| Stick::Titanium(DominatorTitanium { fitted, ..DominatorTitanium::default() });
        let stick = |i: usize, stick| KitStick { id: format!("s{i}"), name: format!("Stick {i}"), stick, left: false };
        let kit = MemoryKit::new(vec![
            stick(1, bar(true)),
            stick(2, bar(false)),
            stick(3, Stick::Plain { leds: 10 }),
            stick(4, bar(true)),
        ]);
        let m = kit.model();
        assert_consistent(&m);
        let zones: Vec<(&str, usize)> = m.zones.iter().map(|z| (z.name.as_str(), z.led_count)).collect();
        assert_eq!(zones, [("Stick 1", 11), ("Stick 2", 0), ("Stick 3", 10), ("Stick 4", 11)]);
        // Upright, side by side in four slots.
        assert_eq!(m.drawing.size_mm, [3.0 * PITCH + 7.7, 135.9]);
        assert_eq!(m.drawing.product.id, crate::products::catalog::MEMORY);
        assert!(m.drawing.groups.is_empty(), "one piece on the layout");
        let l = &m.drawing.leds;
        assert!(l[..11].windows(2).all(|w| w[1].y > w[0].y && w[1].x == w[0].x), "LED 1 at the top");
        assert!(l[11].x > l[0].x + 2.0 * PITCH - 0.01, "stick 3 is two slots on");
        // Each stick's light bar options, under its id and name.
        let mut kit = kit;
        let keys: Vec<String> = kit.options().iter().map(|o| o.key.clone()).collect();
        assert_eq!(keys, ["s1_fitted", "s1_reverse", "s2_fitted", "s2_reverse", "s4_fitted", "s4_reverse"]);
        assert!(kit.options()[2].label.starts_with("Stick 2: "));
        kit.set_option("s2_fitted", &serde_json::json!(true)).unwrap();
        assert_eq!(kit.model().zones[1].led_count, 11);
        assert!(kit.set_option("s3_fitted", &serde_json::json!(true)).is_err(), "a plain stick has none");
        assert!(kit.set_option("s9_fitted", &serde_json::json!(true)).is_err());
        assert!(kit.set_option("fitted", &serde_json::json!(true)).is_err());

        // A stick left to another program keeps its place and its bar, without LEDs.
        kit.sticks[3].left = true;
        let m = kit.model();
        assert_consistent(&m);
        assert_eq!(m.zones[3].led_count, 0);
        assert_eq!(m.drawing.leds.len(), 11 + 11 + 10);
        assert!(m.drawing.product.variant.as_deref().unwrap().ends_with("1 left to another program"));
        let limits = kit.setup_limits();
        assert_eq!((limits["sticks"][3]["left"].clone(), limits["sticks"][3]["leds"].clone()), (json!(true), json!(0)));
        assert_eq!(limits["sticks"][0]["left"], json!(false));
    }

    #[test]
    fn sticks_go_in_the_slots_the_setup_names_and_zones_follow_them() {
        use super::memory::{self, KitStick, MemoryKit, PITCH, SlotLayout, Stick};
        let titanium = || Stick::Titanium(DominatorTitanium::default());
        let stick = |id: &str| KitStick { id: id.into(), name: format!("Stick {id}"), stick: titanium(), left: false };
        // Two sticks: A2 and B2 of four slots, as board manuals have them.
        let mut kit = MemoryKit::new(vec![stick("s19"), stick("s1b")]);
        let setup = kit.setup().unwrap();
        assert_eq!(setup.kind, "memory_slots");
        assert_eq!(setup.value, json!({"slots": 4, "rotation": 0, "sticks": {"s19": 2, "s1b": 4}}));
        assert_eq!(setup.limits["max_slots"], 16);
        let m = kit.model();
        assert_consistent(&m);
        assert_eq!(m.drawing.size_mm, [3.0 * PITCH + 7.7, 135.9]);
        assert!((m.drawing.leds[0].x - (PITCH + 3.85)).abs() < 0.01);
        assert_eq!(m.drawing.paths.iter().filter(|p| p.role == PathRole::Outline).count(), 2, "two empty slots");

        // Swapped: the stick at 0x1B now comes first, in slot 1.
        kit.set_setup(&json!({"slots": 4, "sticks": {"s19": 3, "s1b": 1}})).unwrap();
        let m = kit.model();
        assert_consistent(&m);
        assert_eq!(m.zones[0].name, "Stick s1b");
        assert_eq!(kit.order(), [1, 0]);
        assert!(m.drawing.leds[0].x < 7.7);

        // Turned a quarter round: lying, the first slot at the top.
        kit.set_setup(&json!({"slots": 4, "rotation": 90, "sticks": {"s19": 1, "s1b": 2}})).unwrap();
        let m = kit.model();
        assert_consistent(&m);
        assert_eq!(m.drawing.size_mm, [135.9, 3.0 * PITCH + 7.7]);
        let l = &m.drawing.leds;
        assert!(l[..11].windows(2).all(|w| w[1].x < w[0].x && (w[1].y - w[0].y).abs() < 1e-3), "LED 1 on the right");
        assert!(l[11].y > l[0].y);
        for r in [180, 270] {
            kit.set_setup(&json!({"rotation": r})).unwrap();
            assert_consistent(&kit.model());
        }

        // Twelve sticks, as on a Xeon board, in twelve slots.
        let many: Vec<KitStick> = (0..12).map(|i| stick(&format!("s{i}"))).collect();
        let big = MemoryKit::new(many);
        assert_eq!(big.layout.slots, 12);
        assert_eq!(big.layout.at, (0..12).collect::<Vec<_>>());
        let m = big.model();
        assert_consistent(&m);
        assert_eq!(m.zones.len(), 12);

        // Refused: two sticks in one slot, too few slots, odd turns, slots past 16.
        let ids = vec!["a".to_string(), "b".to_string()];
        assert!(SlotLayout::parse(&json!({"sticks": {"a": 2, "b": 2}}), &ids).unwrap_err().contains("both in slot 2"));
        assert!(SlotLayout::parse(&json!({"slots": 1}), &ids).is_err());
        assert!(SlotLayout::parse(&json!({"rotation": 45}), &ids).is_err());
        assert!(SlotLayout::parse(&json!({"slots": 17}), &ids).is_err());
        assert!(SlotLayout::parse(&json!({"sticks": {"a": 5}}), &ids).is_err(), "slot 5 of 4");
        assert!(SlotLayout::parse(&json!([]), &ids).is_err());
        // Sticks that are gone are dropped; new ones take free slots.
        let l = SlotLayout::parse(&json!({"slots": 8, "sticks": {"gone": 1, "b": 1}}), &ids).unwrap();
        assert_eq!(l.at, [1, 0], "a keeps its default slot 2");
        // Checked without the device: the sticks it names are kept.
        assert_eq!(
            memory::check(&json!({"slots": 8, "rotation": 270, "sticks": {"s18": 8}})).unwrap(),
            json!({"slots": 8, "rotation": 270, "sticks": {"s18": 8}})
        );
        assert!(memory::check(&json!({"sticks": {"s18": 9}})).is_err());
    }
}

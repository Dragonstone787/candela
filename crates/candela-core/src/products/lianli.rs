//! Lian Li: UNI FAN SL-INF (wired and wireless), the UNI HUB SL-INF, the Galahad
//! II LCD AIO and the Universal Screen 8.8″'s LEDs.
//!
//! Sources are in the research note `lianli.md` (Lian Li's product pages and
//! manuals, lian-li-linux (MIT), FanControl.LianLi (MIT), SignalRGB's components and
//! OpenRGB as facts only). What is a guess is marked here and kept configurable.

use super::catalog::{
    ARGB_CHAIN, GALAHAD2_FAN_120, GALAHAD2_FAN_140, GALAHAD2_LCD, GALAHAD2_LCD_PUMP, SL_INF_120,
    SL_INF_WIRELESS_120, UNI_HUB_SL_INF,
};
use super::drawing::{LedSpec, Model, ModelBuilder, PathRole, ProductModel, ScreenSpot, ZoneSpec};
use super::svg::{Path, thick_polyline};
use crate::device::{DeviceError, DeviceOption, DeviceResult, OPTION_GROUP_LAYOUT};
use crate::fan::FanChannel;
use serde_json::Value;
use std::f32::consts::TAU;

/// Draws a fan's frame, opening, hub and `blades` blades in the `w` × `h` cell at
/// `(x0, y0)`; `opening` and `hub` are radii in millimetres.
fn fan_frame(b: &mut ModelBuilder, [x0, y0, w, h]: [f32; 4], opening: f32, hub: f32, blades: usize) {
    fan_frame_of(b, None, [x0, y0, w, h], opening, hub, blades);
}

/// [`fan_frame`] tied to zone `zone` when there is one: a fan placed on its own on
/// the canvas then takes its whole drawing along, not just its lights.
pub(crate) fn fan_frame_of(
    b: &mut ModelBuilder,
    zone: Option<usize>,
    [x0, y0, w, h]: [f32; 4],
    opening: f32,
    hub: f32,
    blades: usize,
) {
    let add = |b: &mut ModelBuilder, role: PathRole, lod: u8, d: String| match zone {
        Some(z) => {
            b.zone_path(z, role, lod, d);
        }
        None => {
            b.path(role, lod, d);
        }
    };
    let (cx, cy) = (x0 + w / 2.0, y0 + h / 2.0);
    add(b, PathRole::Body, 1, Path::new().round_rect(x0, y0, w, h, 5.0).build());
    add(b, PathRole::Detail, 2, Path::new().circle(cx, cy, opening).build());
    add(b, PathRole::Detail, 2, Path::new().circle(cx, cy, hub).build());
    // Blades: curved lines from the hub to the rim, swept clockwise (decorative).
    let mut blade_path = Path::new();
    for k in 0..blades {
        let a = TAU * k as f32 / blades as f32;
        let at = |r: f32, da: f32| [cx + r * (a + da).sin(), cy - r * (a + da).cos()];
        let (p0, p3) = (at(hub, 0.0), at(opening - 1.5, 0.55));
        let (c1, c2) = (at(hub + (opening - hub) * 0.45, 0.05), at(opening - 4.0, 0.35));
        blade_path = blade_path.m(p0[0], p0[1]).c(c1, c2, p3[0], p3[1]);
    }
    add(b, PathRole::Detail, 2, blade_path.build());
}

/// UNI FAN SL-INF 120, wired: 20 addressable LEDs per fan on the UNI HUB SL-INF.
///
/// The hub drives an 8-LED inner port (the ring under the blade hub) and a 12-LED
/// outer port (the frame) per fan [2 src: lian-li-linux, SignalRGB, FanControl.LianLi].
/// Physically the frame light is two straight strips on the top and bottom edges;
/// the 12 frame LEDs most likely run along the top strip left to right with the
/// bottom strip showing the same colours [inferred: SignalRGB puts all 12 along the
/// top, L-Connect's renderer paints both rows from one track, and 40 physical LEDs
/// = 2 × (8 + 12)]. So the bottom strip is drawn as `copies` of the top LEDs.
pub mod sl_inf {
    use super::*;

    /// Width of a fan: Lian Li lists 120 × 122.1 × 25 mm; the extra 2.1 mm is taken
    /// to be the interlocking connector edges on the left and right, the chain axis
    /// [inferred].
    pub const WIDTH: f32 = 122.1;
    pub const HEIGHT: f32 = 120.0;
    pub const INNER_LEDS: usize = 8;
    pub const OUTER_LEDS: usize = 12;
    pub const LEDS: usize = INNER_LEDS + OUTER_LEDS;
    /// Radius of the hub ring as a fraction of the fan: 0.16 (lian-li-linux uses
    /// 0.17 for the wireless fan) [src]. Its first LED at 12 o'clock, clockwise, is a
    /// guess (SignalRGB's wired component starts it at about 9:45).
    pub(crate) const HUB_RING: f32 = 0.16;
    /// The 12 frame LEDs in the fan's unit square: SignalRGB's 12 × 12 grid cell
    /// centres, two on the left chamfer, eight along the top, two on the right
    /// chamfer [src].
    const FRAME: [[f32; 2]; OUTER_LEDS] = [
        [0.042, 0.208],
        [0.125, 0.125],
        [0.208, 0.042],
        [0.292, 0.042],
        [0.375, 0.042],
        [0.458, 0.042],
        [0.542, 0.042],
        [0.625, 0.042],
        [0.708, 0.042],
        [0.792, 0.042],
        [0.875, 0.125],
        [0.958, 0.208],
    ];
    /// Blades drawn (decorative; not from the research).
    const BLADES: usize = 9;

    /// A point of the fan's unit square in the cell at `(x0, y0)`: the square is the
    /// 120 mm frame, centred across the 122.1 mm width.
    fn at(x0: f32, y0: f32, [u, v]: [f32; 2]) -> [f32; 2] {
        [x0 + (WIDTH - HEIGHT) / 2.0 + u * HEIGHT, y0 + v * HEIGHT]
    }

    /// The fan's 20 LEDs in output order for a cell at `(x0, y0)`: the hub ring, then
    /// the top frame strip, each frame LED with its copy on the bottom strip.
    pub fn leds(x0: f32, y0: f32) -> Vec<LedSpec> {
        let mut out = Vec::with_capacity(LEDS);
        for i in 0..INNER_LEDS {
            let a = TAU * i as f32 / INNER_LEDS as f32;
            let [x, y] = at(x0, y0, [0.5 + HUB_RING * a.sin(), 0.5 - HUB_RING * a.cos()]);
            out.push(LedSpec::dot(x, y, 4.0));
        }
        for (k, uv) in FRAME.iter().enumerate() {
            let [x, y] = at(x0, y0, *uv);
            let [_, mirror] = at(x0, y0, [uv[0], 1.0 - uv[1]]);
            let led = if (2..10).contains(&k) {
                LedSpec::rect(x, y, 7.0, 3.0)
            } else {
                LedSpec::dot(x, y, 4.0)
            };
            out.push(led.with_copy(x, mirror));
        }
        out
    }

    /// LED names of one fan.
    pub fn names() -> Vec<String> {
        (1..=INNER_LEDS)
            .map(|i| format!("Hub ring {i}"))
            .chain((1..=OUTER_LEDS).map(|i| format!("Frame strip {i}")))
            .collect()
    }

    /// Draws one fan in the cell at `(x0, y0)` with diffusers tied to `zone`.
    pub fn draw(b: &mut ModelBuilder, x0: f32, y0: f32, zone: usize) {
        fan_frame_of(b, Some(zone), [x0, y0, WIDTH, HEIGHT], 57.0, 22.0, BLADES);
        let [cx, cy] = at(x0, y0, [0.5, 0.5]);
        let r = HUB_RING * HEIGHT;
        b.zone_path(zone, PathRole::Diffuser, 1, Path::new().ring(cx, cy, r + 2.6, r - 2.6).build());
        // The frame strips: the chamfers and the straight run through the LED
        // centres, a little past the end LEDs; the bottom strip mirrors the top.
        let ext = 0.03;
        let line = [
            [FRAME[0][0] - ext, FRAME[0][1] + ext],
            FRAME[2],
            FRAME[9],
            [FRAME[11][0] + ext, FRAME[11][1] + ext],
        ];
        for flip in [false, true] {
            let pts: Vec<[f32; 2]> = line
                .iter()
                .map(|&[u, v]| at(x0, y0, [u, if flip { 1.0 - v } else { v }]))
                .collect();
            b.zone_path(zone, PathRole::Diffuser, 1, Path::new().polygon(&thick_polyline(&pts, 4.5)).build());
        }
    }

    /// One fan as a zone in the cell at `(x0, y0)`.
    pub fn zone(name: impl Into<String>, x0: f32, y0: f32) -> ZoneSpec {
        ZoneSpec::new(name, [x0, y0, WIDTH, HEIGHT], leds(x0, y0))
            .product(SL_INF_120)
            .names(names())
    }

    /// A single SL-INF 120 fan as a whole device (the demo's lone fan).
    pub fn model() -> Model {
        let mut b = ModelBuilder::new(SL_INF_120, [WIDTH, HEIGHT]);
        let z = b.zone(zone("Fan", 0.0, 0.0));
        draw(&mut b, 0.0, 0.0, z);
        b.build()
    }
}

/// One SL-INF 120 fan on its own (the demo's lone fan, a device of one zone).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlInfFan;

impl ProductModel for SlInfFan {
    fn model(&self) -> Model {
        sl_inf::model()
    }
}

/// UNI FAN SL-INF 120 Wireless: 44 addresses per fan [src: lian-li-linux
/// `preview.rs`/`sync_layout`], although Lian Li lists 58 LEDs (three zones: blade
/// and hub, side strip, inner edge of the mirror). The wireless driver
/// (`candela-drivers`, `lianli_wireless`) uses it.
pub mod sl_inf_wireless {
    use super::*;

    pub const LEDS: usize = 44;
    /// Frame size assumed equal to the wired fan's (not researched).
    pub const WIDTH: f32 = sl_inf::WIDTH;
    pub const HEIGHT: f32 = sl_inf::HEIGHT;

    /// The 44 LEDs in the fan's unit square: hub ring (radius 0.17, LED 0 at 12
    /// o'clock, clockwise), top inner-edge row (10), top outer row (8), bottom
    /// inner-edge row (10), bottom outer row (8). `mirrored`: the receiver is
    /// attached on the right, which mirrors every fan (x → 1 − x, the hub ring runs
    /// anticlockwise) [src: lian-li-linux].
    pub fn unit_points(mirrored: bool) -> Vec<[f32; 2]> {
        let mut pts = Vec::with_capacity(LEDS);
        for i in 0..8 {
            let a = TAU * i as f32 / 8.0;
            pts.push([0.5 + 0.17 * a.sin(), 0.5 - 0.17 * a.cos()]);
        }
        let row = |n: usize, y: f32| (0..n).map(move |j| [0.10 + 0.80 * j as f32 / (n - 1) as f32, y]);
        pts.extend(row(10, 0.16));
        pts.extend(row(8, 0.06));
        pts.extend(row(10, 0.84));
        pts.extend(row(8, 0.94));
        if mirrored {
            for p in &mut pts {
                p[0] = 1.0 - p[0];
            }
        }
        pts
    }

    /// One wireless fan as a zone in the cell at `(x0, y0)`.
    pub fn zone(name: impl Into<String>, x0: f32, y0: f32, mirrored: bool) -> ZoneSpec {
        let ox = x0 + (WIDTH - HEIGHT) / 2.0;
        let leds = unit_points(mirrored)
            .into_iter()
            .map(|[u, v]| LedSpec::dot(ox + u * HEIGHT, y0 + v * HEIGHT, 3.5))
            .collect();
        ZoneSpec::new(name, [x0, y0, WIDTH, HEIGHT], leds).product(SL_INF_WIRELESS_120)
    }

    /// Draws one wireless fan with its four strips and hub ring as diffusers.
    pub fn draw(b: &mut ModelBuilder, x0: f32, y0: f32, zone: usize) {
        fan_frame(b, [x0, y0, WIDTH, HEIGHT], 57.0, 22.0, 9);
        let ox = x0 + (WIDTH - HEIGHT) / 2.0;
        let (cx, cy) = (ox + HEIGHT / 2.0, y0 + HEIGHT / 2.0);
        let r = 0.17 * HEIGHT;
        b.zone_path(zone, PathRole::Diffuser, 1, Path::new().ring(cx, cy, r + 2.5, r - 2.5).build());
        for v in [0.06, 0.16, 0.84, 0.94] {
            let y = y0 + v * HEIGHT;
            let d = Path::new()
                .round_rect(ox + 0.07 * HEIGHT, y - 1.8, 0.86 * HEIGHT, 3.6, 1.8)
                .build();
            b.zone_path(zone, PathRole::Diffuser, 1, d);
        }
    }
}

/// UNI HUB SL-INF: four ports ("groups") of up to four daisy-chained SL-INF fans.
/// Each fan is its own zone, in chain order (fan 1 is the one the hub's cable plugs
/// into [inferred]), ports in order; the drawing puts each port's fans side by side
/// in a row, one row per port with fans. A fan mounted reversed or turned is a
/// matter of mirroring or rotating it on the canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct UniHubSlInf {
    /// Fans on each port; the hub can't detect them.
    pub fans: [u8; Self::PORTS],
}

impl UniHubSlInf {
    pub const PORTS: usize = 4;
    pub const MAX_FANS: u8 = 4;
    /// Before the user sets them: the triple pack the hub ships with, on port 1.
    pub const DEFAULT_FANS: [u8; Self::PORTS] = [3, 0, 0, 0];
    /// Gap between the rows of two ports in the drawing.
    const ROW_GAP: f32 = 24.0;

    pub fn new(fans: [u8; Self::PORTS]) -> Self {
        Self {
            fans: fans.map(|n| n.min(Self::MAX_FANS)),
        }
    }

    /// Option key of port `port` (0-based): `fans_1` .. `fans_4`.
    pub fn fans_key(port: usize) -> String {
        format!("fans_{}", port + 1)
    }

    /// Zone name of fan `fan` (0-based) on port `port` (0-based).
    pub fn zone_name(port: usize, fan: usize) -> String {
        format!("Port {} · Fan {}", port + 1, fan + 1)
    }

    /// The lowest duty a port runs at, percent: L-Connect sends `max(10, percent)`,
    /// and the firmware keeps SL-INF fans at about 210 rpm there rather than stopping
    /// them [src: FanControl.LianLi, on hardware].
    pub const MIN_DUTY: u8 = 10;

    /// Fan channel id of port `port` (0-based): `port1` .. `port4`.
    pub fn fan_channel_id(port: usize) -> String {
        format!("port{}", port + 1)
    }
}

impl Default for UniHubSlInf {
    fn default() -> Self {
        Self::new(Self::DEFAULT_FANS)
    }
}

const FANS_HELP: &str = "How many SL-INF fans are chained on this port of the hub (fan 1 is \
    the one the hub's cable plugs into). The hub cannot detect them. 0 leaves the port to the \
    hub's own effect.";

impl ProductModel for UniHubSlInf {
    fn model(&self) -> Model {
        let rows: Vec<(usize, usize)> = self
            .fans
            .iter()
            .enumerate()
            .filter(|(_, n)| **n > 0)
            .map(|(p, n)| (p, usize::from(*n)))
            .collect();
        let widest = rows.iter().map(|r| r.1).max().unwrap_or(1);
        let height = if rows.is_empty() {
            sl_inf::HEIGHT
        } else {
            rows.len() as f32 * (sl_inf::HEIGHT + Self::ROW_GAP) - Self::ROW_GAP
        };
        let mut b = ModelBuilder::new(UNI_HUB_SL_INF, [widest as f32 * sl_inf::WIDTH, height]);
        let total: usize = rows.iter().map(|r| r.1).sum();
        b.variant(match rows.len() {
            0 => "no fans set".to_string(),
            1 => format!("{total} SL-INF 120 fan{} on port {}", plural(total), rows[0].0 + 1),
            n => format!("{total} SL-INF 120 fans on {n} ports"),
        });
        if rows.is_empty() {
            let d = Path::new().round_rect(0.0, 0.0, sl_inf::WIDTH, sl_inf::HEIGHT, 5.0).build();
            b.path(PathRole::Outline, 1, d);
        }
        for (row, &(port, n)) in rows.iter().enumerate() {
            let y = row as f32 * (sl_inf::HEIGHT + Self::ROW_GAP);
            let first = b.zone_count();
            for fan in 0..n {
                let x = fan as f32 * sl_inf::WIDTH;
                let z = b.zone(sl_inf::zone(Self::zone_name(port, fan), x, y));
                sl_inf::draw(&mut b, x, y, z);
            }
            // Each port's chain is one row, placed on its own by default.
            if rows.len() > 1 {
                b.group(format!("Port {}", port + 1), first..first + n);
            }
        }
        b.build()
    }

    fn options(&self) -> Vec<DeviceOption> {
        (0..Self::PORTS)
            .map(|p| {
                DeviceOption::number(
                    Self::fans_key(p),
                    format!("Fans on port {}", p + 1),
                    FANS_HELP,
                    (0.0, f64::from(Self::MAX_FANS), 1.0),
                    "fans",
                    f64::from(self.fans[p]),
                    f64::from(Self::DEFAULT_FANS[p]),
                )
                .in_group(OPTION_GROUP_LAYOUT)
            })
            .collect()
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let port = (0..Self::PORTS)
            .find(|&p| Self::fans_key(p) == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let option = self.options().swap_remove(port);
        // `check` clamps into 0..=4, so the cast cannot wrap.
        let n = option.check(value)?.as_f64().unwrap_or_default().round() as u8;
        self.fans[port] = n;
        Ok(())
    }

    /// One channel per port with fans ("Port 1" ...): each port has one PWM output and
    /// one tachometer, however many fans it chains. Ports set to 0 fans have none.
    fn fan_channels(&self) -> Vec<FanChannel> {
        (0..Self::PORTS)
            .filter(|&p| self.fans[p] > 0)
            .map(|p| {
                FanChannel::fan(Self::fan_channel_id(p), format!("Port {}", p + 1), self.fans[p])
                    .with_min_duty(f32::from(Self::MIN_DUTY))
            })
            .collect()
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Galahad II LCD (`0416:7391`): the pump head's 12 screen LEDs and the AIO's fan
/// lighting channel.
///
/// - Pump head: 72.15 × 73.05 × 61.98 mm with a 2.88″ 480 × 480 screen between two
///   ARGB strips on its left and right edges [src: Lian Li], 6 LEDs each. Lian Li's
///   other bar-style screen lighting is indexed as one loop, so the default order is
///   LED 0–5 down the left bar and 6–11 up the right bar [GUESS]; the old
///   "both bars top to bottom" order is an option. Only the preview depends on it:
///   the pump head takes one colour.
/// - Fans: on the standard version, 8 LEDs per fan (24 for the 360, 16 for the 280,
///   whose fans are 140 mm), a ring with LED 0 at 12 o'clock, clockwise [GUESS: the
///   HydroShift plugin's assumption]; the channel takes 8–50 LEDs (24 by default)
///   [2 src]. On the SL-INF version the fans run off their own UNI HUB SL-INF and
///   nothing is on this channel [src: its manual]. Other ARGB devices on the
///   channel are drawn as a plain chain.
///
/// In the drawing the fans sit in a row above the pump head, like a radiator in the
/// roof of the case, and the live LCD picture goes in the screen rect.
pub mod galahad_ii {
    use super::*;

    pub const PUMP_LEDS: usize = 12;
    pub const LEDS_PER_FAN: usize = 8;
    /// Fan LEDs until the user sets the count: three fans, the AIO's own default.
    pub const FAN_LEDS: usize = 24;
    pub const FAN_LEDS_MIN: usize = 8;
    pub const FAN_LEDS_MAX: usize = 50;
    /// Pump head front, millimetres [src].
    pub const PUMP_W: f32 = 72.15;
    pub const PUMP_H: f32 = 73.05;
    /// The 2.88″ square screen's side: 2.88 × 25.4 / √2.
    pub const SCREEN: f32 = 51.72;
    /// Gap between the fan row and the pump head in the drawing.
    const GAP: f32 = 30.0;
    /// Where the bars sit across the pump face and the LEDs along them [src: Lian Li
    /// page photos, research §4.5].
    const BAR_X: [f32; 2] = [0.06, 0.94];
    const BAR_Y: [f32; 6] = [0.10, 0.26, 0.42, 0.58, 0.74, 0.90];
    /// Ring radius of the stock fans' 8 LEDs, as a fraction of the fan [GUESS].
    const FAN_RING: f32 = 0.2;

    /// Which version of the AIO, which decides what is on the fan channel.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Variant {
        /// Stock ARGB fans on the AIO's fan channel, 8 LEDs each.
        Standard,
        /// The SL-INF version: its fans run off a UNI HUB SL-INF; the channel is empty.
        SlInf,
        /// Other ARGB fans or strips on the channel (8–50 LEDs).
        Custom,
    }

    impl Variant {
        pub const ALL: [Variant; 3] = [Variant::Standard, Variant::SlInf, Variant::Custom];

        pub fn label(self) -> &'static str {
            match self {
                Variant::Standard => "Standard (stock fans on the AIO)",
                Variant::SlInf => "SL-INF (fans on a UNI HUB SL-INF)",
                Variant::Custom => "Other ARGB fans or strips on the AIO",
            }
        }

        pub fn from_label(s: &str) -> Option<Self> {
            Self::ALL.into_iter().find(|v| v.label() == s)
        }

        /// Whether anything is on the AIO's fan channel.
        pub fn has_fans(self) -> bool {
            self != Variant::SlInf
        }
    }

    /// The order of the pump head's 12 LEDs.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum PumpOrder {
        /// One loop: down the left bar, up the right bar [GUESS, the default].
        Loop,
        /// Left bar top to bottom, then right bar top to bottom.
        TopToBottom,
    }

    impl PumpOrder {
        pub const ALL: [PumpOrder; 2] = [PumpOrder::Loop, PumpOrder::TopToBottom];

        pub fn label(self) -> &'static str {
            match self {
                PumpOrder::Loop => "Loop: down the left bar, up the right bar",
                PumpOrder::TopToBottom => "Both bars top to bottom",
            }
        }

        pub fn from_label(s: &str) -> Option<Self> {
            Self::ALL.into_iter().find(|v| v.label() == s)
        }
    }

    pub const OPT_VARIANT: &str = "variant";
    pub const OPT_PUMP_ORDER: &str = "pump_order";
    pub const OPT_FAN_LIGHTING: &str = "fan_lighting";
    const FAN_LIGHTING_HELP: &str = "Whether the fans' lighting cable is plugged into the AIO. \
        Off: the fans get no colours and no lighting commands and leave the canvas, while their \
        speed stays in Fan control (their fan cable is separate).";
    /// Fan channel ids: the pump, and the radiator fans on the AIO's fan header.
    pub const PUMP_CHANNEL: &str = "pump";
    pub const FANS_CHANNEL: &str = "fans";
    /// The pump's floor, percent: lian-li-linux and
    /// FanControl.LianLi never run it lower [2 src].
    pub const PUMP_FLOOR: u8 = 50;
    /// The radiator fans' minimum, percent (L-Connect's slider) [src: FanControl.LianLi].
    pub const FAN_MIN_DUTY: u8 = 10;
    const VARIANT_HELP: &str = "Which Galahad II LCD you have. The standard version's fans plug \
        into the AIO (8 LEDs each); the SL-INF version (box label GA2ALCD36IN) runs its fans off \
        its own UNI HUB SL-INF, so nothing is on the AIO's fan channel; or you may have other \
        ARGB fans or strips on it.";
    const PUMP_ORDER_HELP: &str = "The order of the pump head's 12 LEDs. Lian Li's other \
        light bars count as one loop, so the default is down the left bar and up the right one; \
        this is a guess. It only changes the preview: the pump head shows one colour.";

    /// The Galahad II LCD's geometry and physical setup.
    #[derive(Clone, Debug, PartialEq)]
    pub struct GalahadIi {
        pub variant: Variant,
        /// The fans' lighting is connected to the AIO's fan-lighting channel.
        pub fan_lighting: bool,
        /// LEDs on the fan channel (standard and custom versions).
        pub fan_leds: usize,
        pub pump_order: PumpOrder,
        /// The id of the AIO's LCD, when known.
        pub lcd: Option<String>,
        /// An LCD id prefix to look for when `lcd` is not running.
        pub lcd_match: Option<String>,
    }

    impl Default for GalahadIi {
        fn default() -> Self {
            Self {
                variant: Variant::Standard,
                fan_lighting: true,
                fan_leds: FAN_LEDS,
                pump_order: PumpOrder::Loop,
                lcd: None,
                lcd_match: None,
            }
        }
    }

    impl GalahadIi {
        /// The pump head's LEDs for a face whose top-left is at `(x0, y0)`.
        pub fn pump_leds(&self, x0: f32, y0: f32) -> Vec<LedSpec> {
            let at = |bar: usize, k: usize| {
                LedSpec::rect(x0 + BAR_X[bar] * PUMP_W, y0 + BAR_Y[k] * PUMP_H, 3.0, 6.0)
            };
            let left = (0..6).map(|k| at(0, k));
            match self.pump_order {
                PumpOrder::Loop => left.chain((0..6).rev().map(|k| at(1, k))).collect(),
                PumpOrder::TopToBottom => left.chain((0..6).map(|k| at(1, k))).collect(),
            }
        }

        /// Fans drawn on the channel: 2 × 140 mm for the 280's 16 LEDs, else
        /// 120 mm fans, one per 8 LEDs (a partial last ring keeps its first places).
        fn fans(&self) -> (usize, f32) {
            let n = self.fan_leds.div_ceil(LEDS_PER_FAN).max(1);
            let size = if self.fan_leds == 2 * LEDS_PER_FAN { 140.0 } else { 120.0 };
            (n, size)
        }

        /// Something lit is on the AIO's fan-lighting channel.
        pub fn lit_fans(&self) -> bool {
            self.variant.has_fans() && self.fan_lighting
        }

        fn variant_label(&self) -> String {
            if self.variant.has_fans() && !self.fan_lighting {
                return "fan lighting not connected".to_string();
            }
            match self.variant {
                Variant::SlInf => "SL-INF · fans on a UNI HUB".to_string(),
                Variant::Custom => format!("other ARGB · {} LEDs", self.fan_leds),
                Variant::Standard => match self.fan_leds {
                    24 => "360 · stock fans".to_string(),
                    16 => "280 · stock fans".to_string(),
                    n => format!("stock fans · {n} LEDs"),
                },
            }
        }

        /// The drawing's width, and the height of what sits above the pump head.
        fn frame(&self) -> (f32, f32) {
            if !self.fan_lighting {
                return (PUMP_W, 0.0);
            }
            match self.variant {
                Variant::SlInf => (PUMP_W, 0.0),
                Variant::Custom => (360.0, 40.0 + GAP),
                Variant::Standard => {
                    let (n, size) = self.fans();
                    ((n as f32 * size).max(PUMP_W), size + GAP)
                }
            }
        }
    }

    impl ProductModel for GalahadIi {
        fn model(&self) -> Model {
            let (width, top) = self.frame();
            let mut b = ModelBuilder::new(GALAHAD2_LCD, [width, top + PUMP_H]);
            b.variant(self.variant_label());
            let (px, py) = ((width - PUMP_W) / 2.0, top);
            // Pump head: body, screen, the two light bars. All of it belongs to the
            // pump zone, so a pump head placed on its own (over the CPU on the
            // layout) takes its screen along.
            let pump = b.zone(
                ZoneSpec::new("Pump head", [px, py, PUMP_W, PUMP_H], self.pump_leds(px, py))
                    .product(GALAHAD2_LCD_PUMP)
                    .names((1..=PUMP_LEDS).map(|i| format!("Pump LED {i}")).collect())
                    .mount(Some("cpu")),
            );
            b.zone_path(pump, PathRole::Body, 1, Path::new().round_rect(px, py, PUMP_W, PUMP_H, 6.0).build());
            let (sx, sy) = (px + (PUMP_W - SCREEN) / 2.0, py + (PUMP_H - SCREEN) / 2.0);
            b.zone_path(pump, PathRole::Detail, 3, Path::new().round_rect(sx - 1.5, sy - 1.5, SCREEN + 3.0, SCREEN + 3.0, 2.5).build());
            b.zone_path(pump, PathRole::Screen, 1, Path::new().round_rect(sx, sy, SCREEN, SCREEN, 1.5).build());
            for bx in BAR_X {
                let x = px + bx * PUMP_W;
                let d = Path::new().round_rect(x - 1.8, py + 0.06 * PUMP_H, 3.6, 0.88 * PUMP_H, 1.2).build();
                b.zone_path(pump, PathRole::Diffuser, 1, d);
            }
            b.screen(ScreenSpot {
                lcd: self.lcd.clone(),
                rect_mm: [sx, sy, SCREEN, SCREEN],
                lcd_match: self.lcd_match.clone(),
                pairs_with: Vec::new(),
            });
            match self.variant {
                Variant::SlInf => {}
                _ if !self.fan_lighting => {}
                Variant::Standard => {
                    let (n, size) = self.fans();
                    let x0 = (width - n as f32 * size) / 2.0;
                    let leds: Vec<LedSpec> = (0..self.fan_leds)
                        .map(|i| {
                            let (fan, k) = (i / LEDS_PER_FAN, i % LEDS_PER_FAN);
                            let (cx, cy) = (x0 + (fan as f32 + 0.5) * size, size / 2.0);
                            let a = TAU * k as f32 / LEDS_PER_FAN as f32;
                            let r = FAN_RING * size;
                            LedSpec::dot(cx + r * a.sin(), cy - r * a.cos(), 5.0)
                        })
                        .collect();
                    let names = (0..self.fan_leds)
                        .map(|i| format!("Fan {} LED {}", i / LEDS_PER_FAN + 1, i % LEDS_PER_FAN + 1))
                        .collect();
                    let product = if size > 130.0 { GALAHAD2_FAN_140 } else { GALAHAD2_FAN_120 };
                    let fans = b.zone(
                        ZoneSpec::new("Fans", [x0, 0.0, n as f32 * size, size], leds)
                            .product(product)
                            .names(names)
                            .resizable(FAN_LEDS_MIN, FAN_LEDS_MAX),
                    );
                    for f in 0..n {
                        let x = x0 + f as f32 * size;
                        fan_frame(&mut b, [x, 0.0, size, size], size * 0.475, size * 0.16, 7);
                        let (cx, cy, r) = (x + size / 2.0, size / 2.0, FAN_RING * size);
                        b.zone_path(fans, PathRole::Diffuser, 1, Path::new().ring(cx, cy, r + 3.0, r - 3.0).build());
                    }
                }
                Variant::Custom => {
                    let n = self.fan_leds.max(1) as f32;
                    let leds: Vec<LedSpec> = (0..self.fan_leds)
                        .map(|i| LedSpec::dot((i as f32 + 0.5) * width / n, 20.0, (0.6 * width / n).clamp(2.0, 6.0)))
                        .collect();
                    let fans = b.zone(
                        ZoneSpec::new("Fans", [0.0, 0.0, width, 40.0], leds)
                            .product(ARGB_CHAIN)
                            .resizable(FAN_LEDS_MIN, FAN_LEDS_MAX),
                    );
                    b.zone_path(fans, PathRole::Outline, 1, Path::new().round_rect(0.0, 12.0, width, 16.0, 4.0).build());
                }
            }
            b.build()
        }

        fn options(&self) -> Vec<DeviceOption> {
            let labels = |all: &[&'static str]| all.to_vec();
            let variants: Vec<&str> = Variant::ALL.iter().map(|v| v.label()).collect();
            let orders: Vec<&str> = PumpOrder::ALL.iter().map(|v| v.label()).collect();
            vec![
                DeviceOption::choice(
                    OPT_VARIANT,
                    "Version",
                    VARIANT_HELP,
                    &labels(&variants),
                    self.variant.label(),
                    Variant::Standard.label(),
                )
                .in_group(OPTION_GROUP_LAYOUT),
                DeviceOption::boolean(
                    OPT_FAN_LIGHTING,
                    "Fan lighting connected",
                    FAN_LIGHTING_HELP,
                    self.fan_lighting,
                    true,
                )
                .in_group(OPTION_GROUP_LAYOUT),
                DeviceOption::choice(
                    OPT_PUMP_ORDER,
                    "Pump head LED order",
                    PUMP_ORDER_HELP,
                    &labels(&orders),
                    self.pump_order.label(),
                    PumpOrder::Loop.label(),
                )
                .in_group(OPTION_GROUP_LAYOUT),
            ]
        }

        fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
            let option = self
                .options()
                .into_iter()
                .find(|o| o.key == key)
                .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
            let v = option.check(value)?;
            let text = v.as_str().unwrap_or_default();
            match key {
                OPT_VARIANT => self.variant = Variant::from_label(text).unwrap_or(Variant::Standard),
                OPT_FAN_LIGHTING => self.fan_lighting = v.as_bool().unwrap_or(true),
                _ => self.pump_order = PumpOrder::from_label(text).unwrap_or(PumpOrder::Loop),
            }
            Ok(())
        }

        fn resize(&mut self, zone: usize, leds: usize) -> DeviceResult<()> {
            if zone != 1 || !self.lit_fans() {
                return Err(DeviceError::Unsupported(if zone == 0 {
                    "zone is not resizable".into()
                } else {
                    format!("no zone {zone}")
                }));
            }
            if !(FAN_LEDS_MIN..=FAN_LEDS_MAX).contains(&leds) {
                return Err(DeviceError::Unsupported(format!(
                    "LED count must be {FAN_LEDS_MIN}..={FAN_LEDS_MAX}"
                )));
            }
            self.fan_leds = leds;
            Ok(())
        }

        /// The pump, and the radiator fans unless they run off a UNI HUB SL-INF
        /// (the SL-INF version: its fans are that hub's channels). Whether the AIO keeps
        /// its speeds without power isn't known; the Galahad II Trinity does.
        fn fan_channels(&self) -> Vec<FanChannel> {
            let pump = FanChannel::pump(PUMP_CHANNEL, "Pump", f32::from(PUMP_FLOOR));
            let mut out = vec![pump.kept_without_power()];
            if self.variant.has_fans() {
                let fans = (self.fan_leds / LEDS_PER_FAN).clamp(1, usize::from(u8::MAX)) as u8;
                // No public driver hands these fans to the motherboard (third check,
                // `docs/research/lianli.md` T.7): a speed of their own at the end.
                out.push(
                    FanChannel::fan(FANS_CHANNEL, "Fans", fans)
                        .with_min_duty(f32::from(FAN_MIN_DUTY))
                        .without_hand_back()
                        .kept_without_power(),
                );
            }
            out
        }
    }
}

/// The Universal Screen 8.8″: a screen 8.8″ across at 4:1 with LEDs round its edge,
/// 60 on the version by cable (a USB device of their own beside the screen) and 88
/// on the wireless one. Both are drawn from this outline, so one report of the true
/// order puts both right.
///
/// - The counts are lian-li-linux's [src]; the screen's size from its diagonal and
///   shape, the LEDs' inset round it a guess.
/// - The order is a guess [GUESS]: evenly round the screen's edge from its top-left
///   corner, clockwise, as lian-li-linux's preview draws the cable version's ring;
///   it has no order for the wireless version's yet.
pub mod universal_screen {
    use super::*;
    use crate::products::component::ComponentDef;

    /// The screen, mm.
    pub const SCREEN_MM: [f32; 2] = [217.0, 54.0];
    /// How far outside the screen the LEDs sit, mm.
    pub const INSET: f32 = 4.0;

    /// Where `leds` LEDs sit (mm, in the box round the screen and its LEDs): evenly
    /// round the screen's edge from its top-left corner, clockwise.
    pub fn points(leds: usize) -> Vec<[f32; 2]> {
        let [sw, sh] = SCREEN_MM;
        let perimeter = 2.0 * (sw + sh);
        (0..leds)
            .map(|i| {
                let d = perimeter * (i as f32 + 0.5) / leds as f32;
                let (x, y) = if d < sw {
                    (d, 0.0)
                } else if d < sw + sh {
                    (sw, d - sw)
                } else if d < 2.0 * sw + sh {
                    (2.0 * sw + sh - d, sh)
                } else {
                    (0.0, perimeter - d)
                };
                [x + INSET, y + INSET]
            })
            .collect()
    }

    /// The screen with `leds` LEDs round it as product `id` called `name`, its LEDs
    /// one zone called `zone`, the screen drawn inside them.
    pub fn model(id: &str, name: &str, zone: &str, leds: usize) -> Option<Model> {
        let [sw, sh] = SCREEN_MM;
        let (w, h) = (sw + 2.0 * INSET, sh + 2.0 * INSET);
        let json = serde_json::json!({
            "id": format!("{id}.ring"), "name": "Screen ring", "vendor": "Lian Li", "kind": "other",
            "size_mm": [w, h],
            "groups": [{ "name": "LED", "shape": "points", "points": points(leds), "led_mm": 3.0 }],
        });
        let ring = ComponentDef::parse(&json.to_string()).ok()?;
        let mut b = ModelBuilder::generic(id, name, [w, h]);
        // A part of this drawing, no product of the catalogue.
        let mut spec = ring.zone(zone, 0.0, 0.0, false);
        spec.product = None;
        let z = b.zone(spec);
        ring.draw(&mut b, 0.0, 0.0, z, false);
        let inset = INSET + 2.5;
        b.path(PathRole::Screen, 1, Path::new().round_rect(inset, inset, w - 2.0 * inset, h - 2.0 * inset, 2.0).build());
        Some(b.build())
    }

    /// What its capabilities say about the LEDs' order.
    pub fn note(leds: usize) -> String {
        format!(
            "LED layout: {leds} LEDs, drawn evenly round the screen from its top-left corner, \
             clockwise: a guess, since lian-li-linux has no order for them yet."
        )
    }
}

#[cfg(test)]
mod tests {
    use super::galahad_ii::*;
    use super::*;
    use crate::device::ZoneLayout;
    use crate::products::testing::assert_consistent;
    use serde_json::json;

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 0.02 && (a[1] - b[1]).abs() < 0.02
    }

    #[test]
    fn an_sl_inf_fan_is_a_hub_ring_and_a_mirrored_frame_strip() {
        let m = sl_inf::model();
        assert_consistent(&m);
        let leds = &m.drawing.leds;
        assert_eq!(leds.len(), 20);
        assert_eq!(m.drawing.size_mm, [122.1, 120.0]);
        let ox = 1.05;
        // Hub ring: radius 0.16 × 120 = 19.2 mm, LED 0 at 12 o'clock, clockwise.
        assert!(close([leds[0].x, leds[0].y], [ox + 60.0, 60.0 - 19.2]));
        assert!(close([leds[2].x, leds[2].y], [ox + 60.0 + 19.2, 60.0]));
        assert!(close([leds[4].x, leds[4].y], [ox + 60.0, 60.0 + 19.2]));
        assert!(leds[..8].iter().all(|l| l.copies.is_empty()));
        // Frame: left chamfer, the top from left to right, right chamfer.
        assert!(close([leds[8].x, leds[8].y], [ox + 0.042 * 120.0, 0.208 * 120.0]));
        assert!(close([leds[10].x, leds[10].y], [ox + 0.208 * 120.0, 0.042 * 120.0]));
        assert!(close([leds[19].x, leds[19].y], [ox + 0.958 * 120.0, 0.208 * 120.0]));
        assert!(leds[10..18].windows(2).all(|w| w[1].x > w[0].x && w[1].y == w[0].y));
        // The bottom strip shows the same colours, mirrored top to bottom.
        for l in &leds[8..] {
            assert_eq!(l.copies.len(), 1);
            assert!((l.copies[0][0] - l.x).abs() < 1e-4 && (l.copies[0][1] - (120.0 - l.y)).abs() < 0.02);
        }
        let z = &m.zones[0];
        assert_eq!(z.product.as_deref(), Some("lianli.sl_inf_120"));
        assert_eq!(z.led_names[0], "Hub ring 1");
        assert_eq!(z.led_names[8], "Frame strip 1");
        assert_eq!(m.drawing.paths.iter().filter(|p| p.role == PathRole::Diffuser).count(), 3);
    }

    #[test]
    fn wireless_fans_have_44_leds_and_mirror_on_the_right() {
        let pts = sl_inf_wireless::unit_points(false);
        assert_eq!(pts.len(), 44);
        assert!(close(pts[0], [0.5, 0.33]));
        assert!(close(pts[8], [0.10, 0.16]) && close(pts[17], [0.90, 0.16]));
        assert!(close(pts[18], [0.10, 0.06]) && close(pts[25], [0.90, 0.06]));
        assert!(close(pts[26], [0.10, 0.84]) && close(pts[43], [0.90, 0.94]));
        let m = sl_inf_wireless::unit_points(true);
        assert!(close(m[2], [1.0 - pts[2][0], pts[2][1]]), "hub ring runs anticlockwise");
        let mut b = ModelBuilder::new(SL_INF_WIRELESS_120, [sl_inf_wireless::WIDTH, sl_inf_wireless::HEIGHT]);
        let z = b.zone(sl_inf_wireless::zone("Fan", 0.0, 0.0, false));
        sl_inf_wireless::draw(&mut b, 0.0, 0.0, z);
        let model = b.build();
        assert_consistent(&model);
        assert_eq!(model.zones[0].led_count, 44);
    }

    #[test]
    fn the_hub_has_a_zone_per_fan_in_chain_order() {
        let mut hub = UniHubSlInf::default();
        let m = hub.model();
        assert_consistent(&m);
        let names: Vec<&str> = m.zones.iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names, ["Port 1 · Fan 1", "Port 1 · Fan 2", "Port 1 · Fan 3"]);
        assert!(m.zones.iter().all(|z| z.led_count == 20 && z.resizable.is_none()));
        assert_eq!(m.drawing.size_mm, [3.0 * 122.1, 120.0]);
        assert_eq!(m.drawing.product.variant.as_deref(), Some("3 SL-INF 120 fans on port 1"));
        // Fan 2's cell is right of fan 1's.
        assert_eq!(m.drawing.zones[1].rect_mm, [122.1, 0.0, 122.1, 120.0]);

        let opts = hub.options();
        assert_eq!(opts.len(), 4);
        assert!(opts.iter().all(|o| o.group.as_deref() == Some("layout")));
        assert_eq!(opts[0].key, "fans_1");
        hub.set_option("fans_3", &json!(1)).unwrap();
        hub.set_option("fans_1", &json!(9)).unwrap();
        assert_eq!(hub.fans, [4, 0, 1, 0]);
        assert!(hub.set_option("fans_5", &json!(1)).is_err());
        assert!(hub.set_option("fans_2", &json!("x")).is_err());
        let m = hub.model();
        assert_consistent(&m);
        assert_eq!(m.zones.len(), 5);
        assert_eq!(m.zones[4].name, "Port 3 · Fan 1");
        // One row per port with fans: port 3's fan is in the second row.
        assert_eq!(m.drawing.zones[4].rect_mm[1], 144.0);
        assert_eq!(m.drawing.size_mm, [4.0 * 122.1, 264.0]);
        // Each row is a group, to be placed on its own; one row alone is no group.
        let groups: Vec<(&str, u16, u16)> = m.drawing.groups.iter().map(|g| (g.name.as_str(), g.zone, g.zones)).collect();
        assert_eq!(groups, [("Port 1", 0, 4), ("Port 3", 4, 1)]);
        assert!(UniHubSlInf::default().model().drawing.groups.is_empty());
        // A fan's frame belongs to its zone, so it moves with the fan.
        assert!(m.drawing.paths.iter().any(|p| p.zone == Some(4) && p.role == PathRole::Body));
        let empty = UniHubSlInf::new([0; 4]).model();
        assert!(empty.zones.is_empty() && !empty.drawing.paths.is_empty());
    }

    #[test]
    fn the_galahad_pump_head_is_a_loop_of_two_bars() {
        let aio = GalahadIi::default();
        let m = aio.model();
        assert_consistent(&m);
        assert_eq!(m.zones.len(), 2);
        assert_eq!(m.zones[0].name, "Pump head");
        assert_eq!(m.zones[0].led_count, 12);
        assert_eq!(m.zones[1].led_count, 24);
        assert_eq!(m.zones[1].resizable, Some([8, 50]));
        assert_eq!(m.drawing.size_mm, [360.0, 150.0 + 73.05]);
        assert_eq!(m.drawing.product.variant.as_deref(), Some("360 · stock fans"));
        let pump = &m.drawing.leds[..12];
        let (px, py) = ((360.0 - PUMP_W) / 2.0, 150.0);
        // Down the left bar, then up the right bar.
        assert!(close([pump[0].x, pump[0].y], [px + 0.06 * PUMP_W, py + 0.10 * PUMP_H]));
        assert!(close([pump[5].x, pump[5].y], [px + 0.06 * PUMP_W, py + 0.90 * PUMP_H]));
        assert!(close([pump[6].x, pump[6].y], [px + 0.94 * PUMP_W, py + 0.90 * PUMP_H]));
        assert!(close([pump[11].x, pump[11].y], [px + 0.94 * PUMP_W, py + 0.10 * PUMP_H]));
        // The screen is the square between the bars, with the LCD id when known.
        let screen = m.drawing.screen.as_ref().unwrap();
        assert!((screen.rect_mm[2] - SCREEN).abs() < 0.01 && (screen.rect_mm[3] - SCREEN).abs() < 0.01);
        assert!(screen.rect_mm[0] > pump[0].x && screen.rect_mm[0] + SCREEN < pump[6].x);
        // Fans: rings of 8, LED 0 at the top, clockwise.
        let fans = &m.drawing.leds[12..];
        assert!(close([fans[0].x, fans[0].y], [60.0, 60.0 - 24.0]));
        assert!(close([fans[2].x, fans[2].y], [60.0 + 24.0, 60.0]));
        assert!(close([fans[8].x, fans[8].y], [180.0, 36.0]));
        assert_eq!(m.zones[1].led_names[9], "Fan 2 LED 2");
    }

    #[test]
    fn galahad_variants_and_options() {
        let mut aio = GalahadIi {
            lcd: Some("virtual_lcd:aio".into()),
            ..Default::default()
        };
        let opts = aio.options();
        assert_eq!(
            opts.iter().map(|o| o.key.as_str()).collect::<Vec<_>>(),
            ["variant", "fan_lighting", "pump_order"]
        );
        assert!(opts.iter().all(|o| o.group.as_deref() == Some("layout")));
        aio.set_option("pump_order", &json!("Both bars top to bottom")).unwrap();
        let m = aio.model();
        assert!(m.drawing.leds[6].y < m.drawing.leds[11].y, "right bar top to bottom");
        assert_eq!(m.drawing.screen.as_ref().unwrap().lcd.as_deref(), Some("virtual_lcd:aio"));

        // The 280: two 140 mm fans.
        aio.resize(1, 16).unwrap();
        let m = aio.model();
        assert_consistent(&m);
        assert_eq!(m.drawing.size_mm[0], 280.0);
        assert_eq!(m.zones[1].product.as_deref(), Some("lianli.galahad2_fan_140"));
        assert_eq!(m.drawing.product.variant.as_deref(), Some("280 · stock fans"));
        assert!(aio.resize(1, 51).is_err() && aio.resize(0, 12).is_err());
        // Fan lighting not connected: the fans leave the canvas, their speed stays.
        let mut unlit = aio.clone();
        unlit.set_option(OPT_FAN_LIGHTING, &json!(false)).unwrap();
        let m = unlit.model();
        assert_eq!(m.zones.len(), 1, "pump head only");
        assert!(!unlit.lit_fans());
        assert!(unlit.fan_channels().iter().any(|c| c.id == FANS_CHANNEL));
        assert_eq!(m.drawing.product.variant.as_deref(), Some("fan lighting not connected"));
        // A partial ring keeps its first places.
        aio.resize(1, 10).unwrap();
        let m = aio.model();
        assert_consistent(&m);
        assert_eq!(m.zones[1].led_count, 10);

        // SL-INF: nothing on the fan channel.
        aio.set_option("variant", &json!("SL-INF (fans on a UNI HUB SL-INF)")).unwrap();
        let m = aio.model();
        assert_consistent(&m);
        assert_eq!(m.zones.len(), 1);
        assert_eq!(m.drawing.size_mm, [PUMP_W, PUMP_H]);
        assert!(aio.resize(1, 24).is_err());
        assert!(matches!(m.zones[0].layout, ZoneLayout::Points { .. }));

        aio.set_option("variant", &json!("Other ARGB fans or strips on the AIO")).unwrap();
        let m = aio.model();
        assert_consistent(&m);
        assert_eq!(m.zones[1].product.as_deref(), Some("generic.argb_chain"));
        assert!(aio.set_option("variant", &json!("nope")).is_err());
        assert!(aio.set_option("colour", &json!("x")).is_err());
    }

    #[test]
    fn fan_channels_follow_the_physical_setup() {
        use crate::fan::FanKind;
        // The hub: one channel per port with fans, named like the ports.
        let mut hub = UniHubSlInf::new([3, 3, 1, 0]);
        let ch = hub.fan_channels();
        let ids: Vec<(&str, &str, u8)> = ch.iter().map(|c| (c.id.as_str(), c.name.as_str(), c.fans)).collect();
        assert_eq!(ids, [("port1", "Port 1", 3), ("port2", "Port 2", 3), ("port3", "Port 3", 1)]);
        assert!(ch.iter().all(|c| c.kind == FanKind::Fan && c.min_duty == 10.0 && !c.can_stop && c.has_rpm));
        hub.set_option("fans_4", &json!(2)).unwrap();
        hub.set_option("fans_2", &json!(0)).unwrap();
        let ids: Vec<String> = hub.fan_channels().into_iter().map(|c| c.id).collect();
        assert_eq!(ids, ["port1", "port3", "port4"]);
        assert!(UniHubSlInf::new([0; 4]).fan_channels().is_empty());

        // The Galahad II: the pump (50 % floor) and the radiator fans, 8 LEDs per fan.
        let mut aio = GalahadIi::default();
        let ch = aio.fan_channels();
        assert_eq!((ch[0].id.as_str(), ch[0].kind, ch[0].floor), ("pump", FanKind::Pump, Some(50.0)));
        assert_eq!((ch[1].id.as_str(), ch[1].fans, ch[1].min_duty), ("fans", 3, 10.0));
        aio.resize(1, 16).unwrap();
        assert_eq!(aio.fan_channels()[1].fans, 2);
        assert!(aio.fan_channels().iter().all(|c| c.keeps_without_power));
        // Only the pump can be handed to the motherboard (third check).
        assert_eq!(aio.fan_channels().iter().map(|c| c.can_hand_back).collect::<Vec<_>>(), [true, false]);
        // The SL-INF version's fans are the UNI HUB's channels: only the pump here.
        aio.set_option("variant", &json!("SL-INF (fans on a UNI HUB SL-INF)")).unwrap();
        let ids: Vec<String> = aio.fan_channels().into_iter().map(|c| c.id).collect();
        assert_eq!(ids, ["pump"]);
    }
}

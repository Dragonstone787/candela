//! What each device bound to the controller is, and what that decides: its
//! fans' lowest duty, its LEDs, and a water block's pump.
//!
//! Ported from lian-li-linux (<https://github.com/sgtaziz/lian-li-linux>, commit
//! 09b7ffecc8, Copyright (c) 2026 sgtaziz, MIT licence, see the module docs of
//! [`super`]):
//! - `crates/lianli-devices/src/wireless/fan_type.rs` (`WirelessFanType`: the fan
//!   type codes, `min_duty_percent`, `leds_per_fan`, `total_led_count_override`,
//!   `pump_rpm_range`, `display_name`);
//! - `crates/lianli-devices/src/wireless/discovery.rs` (`parse_device_record`: the
//!   device types);
//! - `crates/lianli-devices/src/wireless/fan_speed.rs` (`apply_pwm_constraints`:
//!   the CL fans' PWM filter);
//! - `crates/lianli-devices/src/wireless/aio.rs` (`pump_rpm_to_timer` and its two
//!   tables);
//! - `crates/lianli-daemon/src/controllers/aio.rs` (`rpm_from_percent`).
//!
//! Candela's own: a pump duty is a share of the pump's top speed (lian-li-linux
//! spans 0 to 100 % from its lowest speed to its top), so the pump's floor is
//! lian-li-linux's lowest speed as such a share.
//!
//! The FLEX fans and the P28 V2 are built from Candela's own description,
//! `docs/protocols/lianli-flex.md` (sections 2.1, 6.1 and 9).

use super::protocol::{Record, SL_INF_MIN_DUTY, TYPE_FANS};

/// A fan group's fans, told by its first fan's type code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// UNI FAN SL V3 Wireless: codes 20-22, and 23-26 for the LCD model.
    SlV3 { lcd: bool },
    /// UNI FAN TL Wireless (TL V2): codes 28-31, and 27 and 32-35 for the LCD
    /// model.
    TlV2 { lcd: bool },
    /// UNI FAN SL-INF Wireless: codes 36-39.
    SlInf,
    /// UNI FAN CL Wireless: codes 41 and 42, and 40, the RL120, which
    /// lian-li-linux drives the same way.
    Cl,
    /// UNI FAN SL-INF FLEX: codes 45, 46, 49 and 50, and 43, 44, 47 and 48 for
    /// the LCD model.
    SlInfFlex { lcd: bool },
    /// UNI FAN TL FLEX: codes 53, 54, 57 and 58, and 51, 52, 55 and 56 for the
    /// LCD model.
    TlFlex { lcd: bool },
    /// UNI FAN SL FLEX: codes 59-62.
    SlFlex,
    /// UNI FAN CL FLEX: codes 126 and 127.
    ClFlex,
    /// UNI FAN P28 V2: code 63.
    P28V2,
    /// Any other code: lit by a component, never sent a speed.
    Other,
}

impl Family {
    pub fn of(code: u8) -> Self {
        match code {
            20..=22 => Self::SlV3 { lcd: false },
            23..=26 => Self::SlV3 { lcd: true },
            27 | 32..=35 => Self::TlV2 { lcd: true },
            28..=31 => Self::TlV2 { lcd: false },
            36..=39 => Self::SlInf,
            40..=42 => Self::Cl,
            43 | 44 | 47 | 48 => Self::SlInfFlex { lcd: true },
            45 | 46 | 49 | 50 => Self::SlInfFlex { lcd: false },
            51 | 52 | 55 | 56 => Self::TlFlex { lcd: true },
            53 | 54 | 57 | 58 => Self::TlFlex { lcd: false },
            59..=62 => Self::SlFlex,
            63 => Self::P28V2,
            126 | 127 => Self::ClFlex,
            _ => Self::Other,
        }
    }

    /// The lowest duty its fans are sent, percent; `None` for fans whose speed
    /// Candela never sets. The P28 V2's own is 8 %: it gets 10, the lowest the
    /// radio's gate lets out for any fan ([`super::protocol::LOWEST_FLOOR`]).
    pub fn min_duty(self) -> Option<u8> {
        match self {
            Self::SlV3 { .. } | Self::SlFlex => Some(14),
            Self::TlV2 { lcd: true } | Self::Cl => Some(10),
            Self::SlInfFlex { .. } | Self::ClFlex | Self::P28V2 => Some(10),
            Self::TlV2 { lcd: false } | Self::TlFlex { .. } => Some(11),
            Self::SlInf => Some(SL_INF_MIN_DUTY),
            Self::Other => None,
        }
    }

    /// LEDs per fan, in wire order one fan after another. An SL FLEX fan takes 26
    /// colours and shows them on both edges, but counts as 52 on the wire
    /// ([`super::protocol::sl_flex_bytes`]).
    pub fn leds_per_fan(self) -> Option<usize> {
        match self {
            Self::SlV3 { .. } => Some(40),
            Self::TlV2 { .. } | Self::TlFlex { .. } | Self::SlFlex => Some(26),
            Self::SlInf | Self::SlInfFlex { .. } => Some(44),
            Self::Cl | Self::ClFlex => Some(24),
            Self::P28V2 => Some(9),
            Self::Other => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::SlV3 { lcd: false } => "UNI FAN SL V3 Wireless",
            Self::SlV3 { lcd: true } => "UNI FAN SL V3 Wireless LCD",
            Self::TlV2 { lcd: false } => "UNI FAN TL Wireless",
            Self::TlV2 { lcd: true } => "UNI FAN TL Wireless LCD",
            Self::SlInf => "UNI FAN SL-INF Wireless",
            Self::Cl => "UNI FAN CL Wireless",
            Self::SlInfFlex { lcd: false } => "UNI FAN SL-INF FLEX",
            Self::SlInfFlex { lcd: true } => "UNI FAN SL-INF LCD FLEX",
            Self::TlFlex { lcd: false } => "UNI FAN TL FLEX",
            Self::TlFlex { lcd: true } => "UNI FAN TL LCD FLEX",
            Self::SlFlex => "UNI FAN SL FLEX",
            Self::ClFlex => "UNI FAN CL FLEX",
            Self::P28V2 => "UNI FAN P28 V2",
            Self::Other => "Wireless fans",
        }
    }

    /// A receiver on the right of the cluster puts its fans in reverse order on
    /// the wire: SL-INF fans, FLEX or not (lian-li-linux reverses no others), and
    /// fans only a component lights, as Candela did before it knew the others.
    pub fn reversed_on_the_right(self) -> bool {
        matches!(self, Self::SlInf | Self::SlInfFlex { .. } | Self::Other)
    }

    /// Its fans' LEDs run mirrored, with the receiver on the right or not. The
    /// SL-INF FLEX uses the SL-INF Wireless's two tables the other way round
    /// (section 9 of the description; which side has which is an open question
    /// there, so this one may turn out swapped on hardware).
    pub fn mirrored(self, right: bool) -> bool {
        match self {
            Self::SlInfFlex { .. } => !right,
            _ => right && self.reversed_on_the_right(),
        }
    }

    /// Known from Candela's own description only, which nobody has tried on
    /// hardware.
    pub fn described(self) -> bool {
        matches!(
            self,
            Self::SlInfFlex { .. } | Self::TlFlex { .. } | Self::SlFlex | Self::ClFlex | Self::P28V2
        )
    }

    /// Its PWM bytes go through the CL's filter ([`cl_filter`]).
    pub fn filtered(self) -> bool {
        matches!(self, Self::Cl | Self::ClFlex)
    }
}

/// The CL's PWM filter (lian-li-linux `apply_pwm_constraints`, for CL and CL V2
/// fans): 153 and 154 go out as 152, 155 as 156.
pub fn cl_filter(pwm: u8) -> u8 {
    match pwm {
        153 | 154 => 152,
        155 => 156,
        p => p,
    }
}

/// A HydroShift II wireless water block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterBlock {
    /// The LCD-C, round screen (device type 10).
    Circle,
    /// The LCD-S, square screen (device type 11).
    Square,
}

/// The slowest pump speed lian-li-linux sends either water block, rpm.
pub const PUMP_LOWEST_RPM: u32 = 1600;
/// LEDs of the pump head's ring, and of each fan on a water block.
pub const WATER_BLOCK_LEDS: usize = 24;
/// The lowest fan duty on a water block, a V150 and a fan type lian-li-linux
/// doesn't know, percent.
pub const CASE_MIN_DUTY: u8 = 10;

impl WaterBlock {
    /// Its pump's top speed, rpm.
    pub fn top_rpm(self) -> u32 {
        match self {
            Self::Circle => 2500,
            Self::Square => 3200,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Circle => "HydroShift II LCD-C Wireless",
            Self::Square => "HydroShift II LCD-S Wireless",
        }
    }

    /// The pump's floor: [`PUMP_LOWEST_RPM`] as a share of its top speed,
    /// percent, rounded up (64 % on the LCD-C, 50 % on the LCD-S).
    pub fn pump_floor(self) -> f32 {
        (PUMP_LOWEST_RPM * 100).div_ceil(self.top_rpm()) as f32
    }

    /// The pump speed for a duty of `percent` of its top speed, rounded as
    /// lian-li-linux rounds it, never below [`PUMP_LOWEST_RPM`]. Not-a-number
    /// counts as full speed.
    pub fn pump_rpm(self, percent: f32) -> u32 {
        let top = self.top_rpm();
        let p = if percent.is_nan() {
            100.0
        } else {
            percent.clamp(0.0, 100.0)
        };
        ((p / 100.0 * top as f32).round() as u32).clamp(PUMP_LOWEST_RPM, top)
    }

    /// The timer value the pump is sent for `rpm` (lian-li-linux
    /// `pump_rpm_to_timer`): a lower timer is a faster pump.
    pub fn pump_timer(self, rpm: u32) -> u16 {
        match self {
            Self::Circle => circle_pump_timer(rpm),
            Self::Square => square_pump_timer(rpm),
        }
    }
}

/// The LCD-C's table (lian-li-linux `circle_pump_timer`).
fn circle_pump_timer(rpm: u32) -> u16 {
    let rpm = rpm.clamp(1600, 2500) as f32;
    let t = if rpm <= 1720.0 {
        1500.0 - (rpm - 1600.0) * 1.667
    } else if rpm <= 1870.0 {
        1300.0 - (rpm - 1720.0) * 2.0
    } else if rpm <= 2000.0 {
        1000.0 - (rpm - 1870.0) * 1.23
    } else if rpm <= 2300.0 {
        840.0 - (rpm - 2000.0) * 2.0
    } else if rpm <= 2400.0 {
        240.0 - (rpm - 2300.0) * 1.8
    } else {
        60.0 - (rpm - 2400.0) * 0.5
    };
    t.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// The LCD-S's table (lian-li-linux `square_pump_timer`).
fn square_pump_timer(rpm: u32) -> u16 {
    let rpm = rpm.clamp(1600, 3200) as f32;
    let t = if rpm <= 1800.0 {
        1590.0 - (rpm - 1600.0) * 0.95
    } else if rpm <= 2000.0 {
        1400.0 - (rpm - 1800.0)
    } else if rpm <= 2200.0 {
        1200.0 - (rpm - 2000.0)
    } else if rpm <= 2400.0 {
        1000.0 - (rpm - 2200.0)
    } else if rpm <= 2600.0 {
        800.0 - (rpm - 2400.0)
    } else if rpm <= 2800.0 {
        580.0 - (rpm - 2600.0) * 1.11
    } else if rpm <= 3000.0 {
        330.0 - (rpm - 2800.0) * 1.2
    } else {
        90.0 - (rpm - 3000.0) * 0.45
    };
    t.clamp(0.0, f32::from(u16::MAX)) as u16
}

/// What a bound device is: by its device type (record byte 18), then, for a fan
/// group, by its first fan's type code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Fans(Family),
    /// HydroShift II wireless: pump, fans and a pump-head ring (device types 10
    /// and 11).
    WaterBlock(WaterBlock),
    /// Strimer Plus Wireless, device types 1-9 (lian-li-linux knows the LEDs of
    /// 1-4 only).
    Strimer(u8),
    /// LANCOOL 217 INF: the case fans' lighting (device type 65).
    Lancool217,
    /// Vector V150 INF: the case fans' lighting and speed (device type 66).
    LancoolV150,
    /// The LED ring of the Universal Screen 8.8″ Wireless (device type 88).
    ScreenRing,
    /// A device type Candela doesn't know.
    Unknown(u8),
}

impl Kind {
    pub fn of(rec: &Record) -> Self {
        match rec.kind {
            TYPE_FANS => Self::Fans(Family::of(rec.fan_type())),
            10 => Self::WaterBlock(WaterBlock::Circle),
            11 => Self::WaterBlock(WaterBlock::Square),
            dt @ 1..=9 => Self::Strimer(dt),
            65 => Self::Lancool217,
            66 => Self::LancoolV150,
            88 => Self::ScreenRing,
            dt => Self::Unknown(dt),
        }
    }

    /// What it is, in names and notes: what the box says.
    pub fn name(self) -> &'static str {
        match self {
            Self::Fans(f) => f.name(),
            Self::WaterBlock(wb) => wb.name(),
            Self::Strimer(_) => "Strimer Plus Wireless",
            Self::Lancool217 => "LANCOOL 217 INF",
            Self::LancoolV150 => "Vector V150 INF",
            Self::ScreenRing => "Universal Screen 8.8″ Wireless",
            Self::Unknown(_) => "Wireless device",
        }
    }

    /// The LEDs of a device of this kind with `fans` fans (one to four for a fan
    /// group, at most four for a water block), when they are known (lian-li-linux
    /// `rgb_render_profile`): the pump head's ring before a water block's fans.
    pub fn leds(self, fans: u8) -> Option<usize> {
        match self {
            Self::Fans(f) => f
                .leds_per_fan()
                .filter(|_| (1..=4).contains(&fans))
                .map(|n| n * usize::from(fans)),
            Self::WaterBlock(_) => (fans <= 4).then(|| WATER_BLOCK_LEDS * (usize::from(fans) + 1)),
            Self::Strimer(1) => Some(116),
            Self::Strimer(2) => Some(132),
            Self::Strimer(3) => Some(174),
            Self::Strimer(4) => Some(88),
            Self::Lancool217 => Some(96),
            Self::LancoolV150 | Self::ScreenRing => Some(88),
            Self::Strimer(_) | Self::Unknown(_) => None,
        }
    }

    /// The lowest duty its fans are sent, percent, when Candela sets their
    /// speed: lian-li-linux leaves the Strimer, the Lancool 217 and the screen
    /// ring without fans.
    pub fn fan_floor(self) -> Option<u8> {
        match self {
            Self::Fans(f) => f.min_duty(),
            Self::WaterBlock(_) | Self::LancoolV150 => Some(CASE_MIN_DUTY),
            Self::Strimer(_) | Self::Lancool217 | Self::ScreenRing | Self::Unknown(_) => None,
        }
    }

    /// Its LEDs depend on how many fans it reports (and which side its
    /// receiver is on).
    pub fn lit_by_fans(self) -> bool {
        matches!(self, Self::Fans(_) | Self::WaterBlock(_))
    }

    /// lian-li-linux's README doesn't mark it as tested on hardware yet.
    pub fn untested(self) -> bool {
        matches!(
            self,
            Self::Fans(Family::Cl) | Self::Lancool217 | Self::LancoolV150 | Self::ScreenRing
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lianli_wireless::protocol::{RECORD_LEN, RECORD_MARKER, parse_record};

    fn record(device_type: u8, types: [u8; 4]) -> Record {
        let mut r = [0u8; RECORD_LEN];
        r[..6].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
        r[12] = 8;
        r[13] = 2;
        r[18] = device_type;
        r[19] = 3;
        r[24..28].copy_from_slice(&types);
        r[41] = RECORD_MARKER;
        parse_record(&r).unwrap()
    }

    #[test]
    fn fan_types_are_told_as_lian_li_linux_tells_them() {
        let family = |code| Family::of(code);
        for code in 20..=22 {
            assert_eq!(family(code), Family::SlV3 { lcd: false });
        }
        for code in 23..=26 {
            assert_eq!(family(code), Family::SlV3 { lcd: true });
        }
        for code in [27, 32, 33, 34, 35] {
            assert_eq!(family(code), Family::TlV2 { lcd: true });
        }
        for code in 28..=31 {
            assert_eq!(family(code), Family::TlV2 { lcd: false });
        }
        for code in 36..=39 {
            assert_eq!(family(code), Family::SlInf);
        }
        for code in 40..=42 {
            assert_eq!(family(code), Family::Cl);
        }
        // Section 2.1 of the description.
        for (codes, lcd) in [([43, 44, 47, 48], true), ([45, 46, 49, 50], false)] {
            for code in codes {
                assert_eq!(family(code), Family::SlInfFlex { lcd });
                assert_eq!(family(code + 8), Family::TlFlex { lcd });
            }
        }
        for code in 59..=62 {
            assert_eq!(family(code), Family::SlFlex);
        }
        assert_eq!((family(63), family(126), family(127)), (Family::P28V2, Family::ClFlex, Family::ClFlex));
        // Unknown codes: not driven.
        for code in [0, 19, 64, 125, 128, 200, 255] {
            assert_eq!(family(code), Family::Other, "{code}");
            assert_eq!(family(code).min_duty(), None);
        }
    }

    #[test]
    fn floors_and_leds_are_lian_li_linuxs() {
        let floors = [
            (Family::SlV3 { lcd: false }, 14, 40),
            (Family::SlV3 { lcd: true }, 14, 40),
            (Family::TlV2 { lcd: true }, 10, 26),
            (Family::TlV2 { lcd: false }, 11, 26),
            (Family::SlInf, 11, 44),
            (Family::Cl, 10, 24),
            // The description's; the P28 V2's 8 % is raised to 10.
            (Family::SlInfFlex { lcd: true }, 10, 44),
            (Family::SlInfFlex { lcd: false }, 10, 44),
            (Family::TlFlex { lcd: true }, 11, 26),
            (Family::TlFlex { lcd: false }, 11, 26),
            (Family::SlFlex, 14, 26),
            (Family::ClFlex, 10, 24),
            (Family::P28V2, 10, 9),
        ];
        for (f, floor, leds) in floors {
            assert_eq!(
                (f.min_duty(), f.leds_per_fan()),
                (Some(floor), Some(leds)),
                "{f:?}"
            );
        }
        assert!(Family::SlInf.reversed_on_the_right() && Family::Other.reversed_on_the_right());
        for f in [
            Family::SlV3 { lcd: false },
            Family::TlV2 { lcd: true },
            Family::Cl,
            Family::TlFlex { lcd: false },
            Family::SlFlex,
            Family::ClFlex,
            Family::P28V2,
        ] {
            assert!(!f.reversed_on_the_right(), "{f:?}");
            assert!(!f.mirrored(false) && !f.mirrored(true), "{f:?}");
        }
        // The SL-INF FLEX: its fans reversed like the SL-INF's, its LEDs mirrored
        // on the other side.
        let flex = Family::SlInfFlex { lcd: false };
        assert!(flex.reversed_on_the_right());
        assert_eq!((flex.mirrored(false), flex.mirrored(true)), (true, false));
        assert_eq!((Family::SlInf.mirrored(false), Family::SlInf.mirrored(true)), (false, true));
        assert!(Family::Cl.filtered() && Family::ClFlex.filtered());
        assert!(!Family::SlInf.filtered() && !Family::TlFlex { lcd: true }.filtered());
        // lian-li-linux `normal_pwm_retains_stop_floors_filters_and_slot_order`.
        assert_eq!(
            [153, 154, 155, 152, 156, 255].map(cl_filter),
            [152, 152, 156, 152, 156, 255]
        );
    }

    #[test]
    fn device_types_decide_before_fan_types() {
        assert_eq!(Kind::of(&record(0, [41; 4])), Kind::Fans(Family::Cl));
        assert_eq!(
            Kind::of(&record(10, [41, 41, 0, 30])),
            Kind::WaterBlock(WaterBlock::Circle)
        );
        assert_eq!(
            Kind::of(&record(11, [0; 4])),
            Kind::WaterBlock(WaterBlock::Square)
        );
        for dt in 1..=9 {
            assert_eq!(Kind::of(&record(dt, [36; 4])), Kind::Strimer(dt));
        }
        assert_eq!(Kind::of(&record(65, [1; 4])), Kind::Lancool217);
        assert_eq!(Kind::of(&record(66, [1; 4])), Kind::LancoolV150);
        assert_eq!(Kind::of(&record(88, [0; 4])), Kind::ScreenRing);
        assert_eq!(Kind::of(&record(99, [36; 4])), Kind::Unknown(99));
        // lian-li-linux `strimer_profiles_require_a_known_physical_layout`.
        for (dt, leds) in [(1, 116), (2, 132), (3, 174), (4, 88)] {
            assert_eq!(Kind::Strimer(dt).leds(0), Some(leds));
        }
        for dt in 5..=9 {
            assert_eq!(Kind::Strimer(dt).leds(0), None);
        }
        assert_eq!(Kind::Lancool217.leds(2), Some(96));
        assert_eq!(
            (Kind::LancoolV150.leds(3), Kind::ScreenRing.leds(0)),
            (Some(88), Some(88))
        );
        // The pump head's 24 before 24 per fan.
        assert_eq!(Kind::WaterBlock(WaterBlock::Square).leds(3), Some(96));
        assert_eq!(Kind::WaterBlock(WaterBlock::Circle).leds(0), Some(24));
        assert_eq!(Kind::Fans(Family::SlV3 { lcd: true }).leds(4), Some(160));
        assert_eq!(Kind::Fans(Family::Other).leds(2), None);
        // lian-li-linux `render_profiles_reject_unrenderable_wireless_layouts`.
        assert_eq!(
            (
                Kind::Fans(Family::Cl).leds(0),
                Kind::Fans(Family::Cl).leds(5)
            ),
            (None, None)
        );
        assert_eq!(Kind::WaterBlock(WaterBlock::Circle).leds(5), None);
        assert_eq!(Kind::Strimer(2).name(), "Strimer Plus Wireless");
        assert_eq!(
            Kind::Fans(Family::TlV2 { lcd: true }).name(),
            "UNI FAN TL Wireless LCD"
        );
        // Fans: the families', the water block's and the V150's; none elsewhere.
        assert_eq!(Kind::WaterBlock(WaterBlock::Circle).fan_floor(), Some(10));
        assert_eq!(Kind::LancoolV150.fan_floor(), Some(10));
        for k in [
            Kind::Strimer(1),
            Kind::Lancool217,
            Kind::ScreenRing,
            Kind::Unknown(99),
        ] {
            assert_eq!(k.fan_floor(), None, "{k:?}");
        }
    }

    #[test]
    fn pump_timers_follow_lian_li_linuxs_tables() {
        // lian-li-linux `circle_curve_spans_each_segment` and `..._clamps_to_range`.
        let circle = |rpm| WaterBlock::Circle.pump_timer(rpm);
        for (rpm, timer) in [
            (1600, 1500),
            (1700, 1333),
            (1800, 1140),
            (1900, 963),
            (2100, 640),
            (2350, 150),
            (2450, 35),
            (2500, 10),
        ] {
            assert_eq!(circle(rpm), timer, "{rpm} rpm");
        }
        assert_eq!((circle(1000), circle(5000)), (circle(1600), circle(2500)));
        // `square_curve_spans_each_segment` and `..._clamps_to_range`.
        let square = |rpm| WaterBlock::Square.pump_timer(rpm);
        for (rpm, timer) in [
            (1600, 1590),
            (1700, 1495),
            (1900, 1300),
            (2100, 1100),
            (2300, 900),
            (2500, 700),
            (2700, 469),
            (2900, 210),
            (3100, 45),
            (3200, 0),
        ] {
            assert_eq!(square(rpm), timer, "{rpm} rpm");
        }
        assert_eq!((square(100), square(9999)), (square(1600), square(3200)));
    }

    #[test]
    fn pump_duties_are_shares_of_the_top_speed_never_below_1600_rpm() {
        let (c, s) = (WaterBlock::Circle, WaterBlock::Square);
        assert_eq!((c.top_rpm(), s.top_rpm()), (2500, 3200));
        assert_eq!((c.pump_floor(), s.pump_floor()), (64.0, 50.0));
        assert_eq!(c.pump_rpm(c.pump_floor()), PUMP_LOWEST_RPM);
        assert_eq!(s.pump_rpm(s.pump_floor()), PUMP_LOWEST_RPM);
        assert_eq!((c.pump_rpm(100.0), s.pump_rpm(100.0)), (2500, 3200));
        assert_eq!((c.pump_rpm(80.0), s.pump_rpm(75.0)), (2000, 2400));
        // Below the floor, past the top, not a number: within the range.
        assert_eq!((c.pump_rpm(0.0), s.pump_rpm(10.0)), (1600, 1600));
        assert_eq!((c.pump_rpm(250.0), c.pump_rpm(f32::NAN)), (2500, 2500));
    }
}

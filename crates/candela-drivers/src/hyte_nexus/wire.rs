//! The messages of `docs/protocols/hyte-nexus.md`: building the ones Candela sends
//! (section 6), the allow-list every one of them passes ([`allowed`]), and reading
//! the replies (sections 4 and 10).

use candela_core::Rgb;

/// Which of the three devices it is: the product id says (section 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Model {
    Np50,
    Q60,
    Q80,
}

impl Model {
    pub(super) const fn pid(self) -> u16 {
        match self {
            Model::Np50 => 0x0901,
            Model::Q60 => 0x0400,
            Model::Q80 => 0x0403,
        }
    }

    pub(super) fn of(pid: u16) -> Option<Self> {
        [Model::Np50, Model::Q60, Model::Q80]
            .into_iter()
            .find(|m| m.pid() == pid)
    }

    pub(super) fn cooler(self) -> bool {
        self != Model::Np50
    }

    /// Its Nexus Link ports (section 4.3).
    pub(super) fn ports(self) -> u8 {
        if self.cooler() { 2 } else { 3 }
    }
}

/// The lowest pump value that still runs the pump (section 8.2). Nothing below it
/// ever goes out, and never 0.
pub(super) const PUMP_VALUE_MIN: u8 = 31;
/// The pump value HYTE's app doesn't exceed while turbo is off (section 8.2).
pub(super) const PUMP_VALUE_QUIET: u8 = 55;
/// The fan duty HYTE's app doesn't exceed while turbo is off (section 8.2).
pub(super) const FAN_QUIET: u8 = 70;
/// Candela's lowest fan duty: no source says what a fan does below it.
pub(super) const FAN_MIN: u8 = 20;
/// Candela's pump floor in percent: HYTE's app's lowest duties give value 31, and
/// this one 35.
pub(super) const PUMP_FLOOR: u8 = 50;

/// The pump values for 46 to 100 % (section 8.2).
const PUMP_VALUES: [u8; 55] = [
    31, 32, 33, 34, 35, 36, 36, 37, 38, 39, 40, 41, 42, 45, 45, 45, 47, 48, 49, 50, 51, 52, 54, 55,
    56, 58, 59, 60, 61, 61, 62, 63, 65, 65, 69, 71, 72, 74, 75, 76, 77, 78, 80, 80, 81, 85, 87, 88,
    92, 94, 95, 95, 99, 99, 100,
];

/// The pump value for a duty: never below the floor's.
pub(super) fn pump_value(duty: u8) -> u8 {
    PUMP_VALUES[usize::from(duty.clamp(PUMP_FLOOR, 100)) - 46]
}

pub(super) const STATUS: [u8; 4] = [0xFF, 0xCC, 0x01, 0x00];

/// The firmware request (section 10.1): with four zeros to the NP50, the bare three
/// bytes to a cooler, as HQ shows it and NS sends it (question 28).
pub(super) fn firmware(model: Model) -> &'static [u8] {
    if model.cooler() {
        &[0xFF, 0xDD, 0x02]
    } else {
        &[0xFF, 0xDD, 0x02, 0, 0, 0, 0]
    }
}

pub(super) const SECOND_PUMP: [u8; 3] = [0xFF, 0xCC, 0x09];
/// The coolers' lighting: Candela's, and the cooler's own again.
pub(super) const LIGHTS_TAKE: [u8; 4] = [0xFF, 0xDD, 0x03, 0x00];
pub(super) const LIGHTS_GIVE: [u8; 4] = [0xFF, 0xDD, 0x03, 0x01];

pub(super) fn port_list(port: u8) -> [u8; 4] {
    [0xFF, 0xCC, 0x01, port]
}

/// The mode byte of the control message: leave the mode, or software. Motherboard
/// mode isn't sent (see the module's "Handing back").
pub(super) const KEEP: u8 = 0x00;
pub(super) const SOFTWARE: u8 = 0x01;

/// The control message (section 4.4): the mode, and the 4-pin duty or the pump
/// value. 15 bytes with the hub's own turbo and animation copied on firmware whose
/// status has 20 bytes, else 12; the NP50's duty alone always 12.
pub(super) fn control(model: Model, mode: u8, value: u8, status: &Status) -> Vec<u8> {
    let mut m = vec![0xFF, 0xCC, 0x02, 0x00, mode, value, 0, 0, 0];
    match status.extra {
        Some(extra) if model.cooler() || mode != KEEP => {
            m.push(if model.cooler() { extra.turbo } else { 0x01 });
            m.extend(extra.animation);
            if !model.cooler() && extra.animation[4] == 0 {
                // The NP50 reports a brightness of 0: at full brightness, as NS has
                // it. A cooler gets what its status gave, zeros too (question 29).
                m[14] = 100;
            }
        }
        _ => m.extend([0; 3]),
    }
    m
}

/// The port duty message (section 4.5): `duty` in all 18 slots, for each fan a slot
/// can have where `devices` doesn't tell. The hub ignores the slots without a fan, and
/// a fan that isn't recognised or was plugged in just now doesn't get 0.
pub(super) fn port_duties(port: u8, devices: &[Slot], duty: u8) -> Vec<u8> {
    let mut m = vec![0xFF, 0xCC, 0x02, port];
    for n in 1..=18u8 {
        let fans = devices
            .iter()
            .find(|d| d.number == n)
            .map_or(0, |d| d.kind.fans());
        let fans = if fans == 0 { 3 } else { fans };
        let at = |fan: u8| if fans >= fan { duty } else { 0 };
        m.extend([n, 0, at(1), 0, 0, 0, at(2), at(3), 0]);
    }
    m
}

/// At most this many LEDs on a channel (section 9.1).
pub(super) const CHANNEL_LEDS: usize = 249;

/// One channel's colour frame, HYTE's app's way (section 4.6, way A).
pub(super) fn colours(channel: u8, leds: &[Rgb]) -> Vec<u8> {
    let mut m = vec![0xFF, 0xEE, 0x01, channel, 0x01, 0x68, 0x00];
    for c in leds.iter().take(CHANNEL_LEDS) {
        m.extend([c.g, c.r, c.b]);
    }
    if m.len() < 90 {
        m.resize(90, 0);
    }
    m
}

/// The allow-list (sections 6 and 11): everything that may ever be sent, checked
/// byte by byte right before the write. `second_pump` is whether the device has
/// the second pump's reading (section 10.4). Nothing at all goes to a THICC Q80,
/// which isn't opened (question 26).
pub(super) fn allowed(model: Model, second_pump: bool, m: &[u8]) -> bool {
    if model == Model::Q80 {
        return false;
    }
    match m {
        [0xFF, 0xCC, 0x01, port] => *port <= model.ports(),
        [0xFF, 0xCC, 0x09] => second_pump && model.cooler(),
        [0xFF, 0xDD, 0x02, 0, 0, 0, 0] => !model.cooler(),
        [0xFF, 0xDD, 0x02] => model.cooler(),
        [0xFF, 0xDD, 0x03, 0 | 1] => model.cooler(),
        [
            0xFF,
            0xCC,
            0x02,
            0,
            mode @ (KEEP | SOFTWARE),
            value,
            0,
            0,
            0,
            rest @ ..,
        ] => {
            let value_ok = match (model.cooler(), *mode) {
                (true, _) => (PUMP_VALUE_MIN..=100).contains(value),
                (false, KEEP) => (FAN_MIN..=100).contains(value),
                (false, _) => *value <= 100,
            };
            let rest_ok = match rest {
                [0, 0, 0] => true,
                [turbo, _, _, _, _, brightness] => {
                    *turbo <= 1 && *brightness <= 100 && (model.cooler() || *mode == SOFTWARE)
                }
                _ => false,
            };
            value_ok && rest_ok
        }
        [0xFF, 0xCC, 0x02, port, blocks @ ..] => {
            let duty = |d: u8| d == 0 || (FAN_MIN..=100).contains(&d);
            (1..=model.ports()).contains(port)
                && blocks.len() == 18 * 9
                && blocks.chunks(9).enumerate().all(|(i, b)| {
                    usize::from(b[0]) == i + 1
                        && b[1] == 0
                        && b[3..6] == [0; 3]
                        && b[8] == 0
                        && b[2] != 0
                        && [b[2], b[6], b[7]].into_iter().all(duty)
                })
        }
        [0xFF, 0xEE, 0x01, 1..=4, 0x01, 0x68, 0x00, _, ..] => {
            (90..=7 + 3 * CHANNEL_LEDS).contains(&m.len())
        }
        _ => false,
    }
}

/// What newer firmware adds to the status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Extra {
    /// 00 on, 01 off (coolers).
    pub(super) turbo: u8,
    /// The firmware's own animation: type, R, G, B, brightness.
    pub(super) animation: [u8; 5],
}

/// The status reply (section 4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Status {
    pub(super) mode: u8,
    pub(super) warning: u8,
    /// Bytes 5–6: the coolers' inlet.
    pub(super) inlet: [u8; 2],
    /// Bytes 7–8: the coolers' outlet, the NP50's probe.
    pub(super) outlet: [u8; 2],
    /// Bytes 9–10: the pump, or the 4-pin header.
    pub(super) speed: [u8; 2],
    pub(super) extra: Option<Extra>,
}

impl Status {
    pub(super) const LONGEST: usize = 20;

    /// `None` for anything that isn't a whole status reply: a late port list also
    /// starts FF CC, and an empty one's third byte may be 00 too, but it is longer.
    pub(super) fn parse(r: &[u8]) -> Option<Self> {
        if !(14..=Self::LONGEST).contains(&r.len()) || r[..3] != [0xFF, 0xCC, 0x00] {
            return None;
        }
        Some(Self {
            mode: r[12],
            warning: r[13],
            inlet: [r[5], r[6]],
            outlet: [r[7], r[8]],
            speed: [r[9], r[10]],
            extra: (r.len() == Self::LONGEST).then(|| Extra {
                turbo: r[14].min(1),
                animation: [r[15], r[16], r[17], r[18], r[19].min(100)],
            }),
        })
    }

    /// Whether the user chose HYTE's quieter limits (section 8.2).
    pub(super) fn turbo_off(&self) -> bool {
        self.extra.is_some_and(|e| e.turbo == 1)
    }
}

/// A Nexus Link device's type (section 2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Ls10,
    Ls30,
    Fp12,
    Duo,
    Trio,
    Kit40,
    Kit70,
    Unknown,
}

impl Kind {
    fn of(byte: u8) -> Self {
        match byte {
            1 => Kind::Ls10,
            2 => Kind::Ls30,
            3 => Kind::Fp12,
            4 => Kind::Duo,
            5 => Kind::Trio,
            6 => Kind::Kit40,
            7 => Kind::Kit70,
            _ => Kind::Unknown,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Kind::Ls10 => "LS10",
            Kind::Ls30 => "LS30",
            Kind::Fp12 => "FP12",
            Kind::Duo => "FP12 Duo",
            Kind::Trio => "FP12 Trio",
            Kind::Kit40 => "LNY 40/60",
            Kind::Kit70 => "LNY 70",
            Kind::Unknown => "Device",
        }
    }

    pub(super) fn fans(self) -> u8 {
        match self {
            Kind::Fp12 => 1,
            Kind::Duo => 2,
            Kind::Trio => 3,
            _ => 0,
        }
    }

    /// Whether it may have a fan: also a type this driver doesn't know.
    pub(super) fn needs_duty(self) -> bool {
        self.fans() > 0 || self == Kind::Unknown
    }
}

/// One device on a port, from its slot of the port reply (section 4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Slot {
    pub(super) number: u8,
    pub(super) kind: Kind,
    pub(super) leds: u8,
    raw: [u8; 12],
}

impl Slot {
    /// What makes a list another list: not the readings.
    pub(super) fn identity(&self) -> (u8, Kind, u8) {
        (self.number, self.kind, self.leds)
    }

    /// Its fans' speeds (section 10.3).
    pub(super) fn speeds(&self) -> Vec<u32> {
        let r = &self.raw;
        let turns = |per: f64, h: u8, l: u8| {
            let raw = f64::from(h) + f64::from(l) / 100.0;
            if raw > 0.0 {
                (per / raw).round() as u32
            } else {
                0
            }
        };
        let digits = |h: u8, l: u8| u32::from(h % 10) * 1000 + u32::from(l) * 10;
        match self.kind {
            Kind::Fp12 => vec![turns(15_000.0, r[8], r[9])],
            Kind::Duo => vec![turns(1_500.0, r[8], r[9]), turns(1_500.0, r[4], r[5])],
            Kind::Trio => vec![digits(r[8], r[9]), digits(r[4], r[5]), digits(r[10], r[11])],
            _ => Vec::new(),
        }
    }

    /// Its fans' temperature, if they have a probe.
    pub(super) fn temperature(&self) -> Option<f64> {
        (self.kind.fans() > 0)
            .then(|| celsius(&FAN_CHART, [self.raw[6], self.raw[7]]))
            .flatten()
    }
}

/// What a port reply says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PortReply {
    /// The hub has no list yet: the one from before stays.
    NotYet,
    /// The reply ended before the list did: what is missing may be fans.
    Cut,
    Devices(Vec<Slot>),
}

pub(super) const PORT_REPLY: usize = 240;

/// Reads a port reply: the slots up to the first without a type (section 4.3), or all
/// that a port can have. A list without that end isn't complete.
/// `None` for anything else, such as a status reply that came late.
pub(super) fn parse_port(r: &[u8]) -> Option<PortReply> {
    if !(24..=PORT_REPLY).contains(&r.len()) {
        return None;
    }
    if r[..2] == [0, 0] {
        return Some(PortReply::NotYet);
    }
    if r[..2] != [0xFF, 0xCC] {
        return None;
    }
    let mut out = Vec::new();
    let mut whole = false;
    // The 19th slot says more than the allowed 18 are connected (the status warns
    // of it); the last is reserved.
    for s in r.chunks_exact(12).take(18) {
        if s[3] == 0 {
            whole = true;
            break;
        }
        let kind = Kind::of(s[3]);
        let leds = match (kind, s[5]) {
            _ if kind.fans() > 0 => 0,
            (Kind::Kit40, 0) => 40,
            (Kind::Kit70, 0) => 44,
            (_, n) => n,
        };
        let mut raw = [0; 12];
        raw.copy_from_slice(s);
        out.push(Slot {
            number: s[2],
            kind,
            leds,
            raw,
        });
    }
    Some(if whole || out.len() == 18 {
        PortReply::Devices(out)
    } else {
        PortReply::Cut
    })
}

/// The firmware version: four numbers (section 10.1), at byte 3 or, after a 00,
/// at byte 4.
pub(super) fn parse_firmware(r: &[u8]) -> Option<[u8; 4]> {
    let v = match r {
        [0xFF, 0xDD, 0x02, 0, a, b, c, d] | [0xFF, 0xDD, 0x02, a, b, c, d, ..] if r.len() <= 8 => {
            [*a, *b, *c, *d]
        }
        _ => return None,
    };
    Some(v)
}

/// The second pump's speed (section 10.4).
pub(super) fn parse_second_pump(r: &[u8]) -> Option<u32> {
    match r {
        [0xFF, 0xCC, 0x09, h, l, _, _] => Some(rpm([*h, *l])),
        _ => None,
    }
}

/// The 4-pin header's and the pumps' speed (section 10.3).
pub(super) fn rpm([h, l]: [u8; 2]) -> u32 {
    let raw = u32::from(h) * 100 + u32::from(l);
    (150_000 + raw / 2).checked_div(raw).unwrap_or(0)
}

/// A temperature from its raw bytes by a chart whose first entry is 1 °C (section
/// 10.2); `None` outside the chart, as without a probe.
pub(super) fn celsius(chart: &[u16; 75], [h, l]: [u8; 2]) -> Option<f64> {
    let volts = 3300.0 * (f64::from(h) * 100.0 + f64::from(l)) / 4096.0;
    chart.windows(2).enumerate().find_map(|(i, w)| {
        let (warm, cold) = (f64::from(w[1]), f64::from(w[0]));
        (warm..=cold)
            .contains(&volts)
            .then(|| 1.0 + i as f64 + (cold - volts) / (cold - warm))
    })
}

/// HYTE's chart for the liquid and the NP50's probe: millivolts at 1 to 75 °C.
pub(super) const PUMP_CHART: [u16; 75] = [
    3033, 3025, 3012, 3009, 3000, 2995, 2987, 2980, 2976, 2968, 2954, 2949, 2943, 2932, 2918, 2890,
    2882, 2874, 2866, 2840, 2832, 2826, 2789, 2773, 2755, 2740, 2715, 2694, 2682, 2669, 2644, 2631,
    2611, 2591, 2570, 2555, 2530, 2515, 2496, 2469, 2452, 2433, 2408, 2387, 2361, 2346, 2318, 2299,
    2277, 2261, 2233, 2207, 2180, 2155, 2133, 2103, 2084, 2058, 2034, 2011, 1988, 1964, 1930, 1911,
    1884, 1858, 1836, 1807, 1781, 1761, 1734, 1704, 1681, 1654, 1643,
];

/// HYTE's chart for the fans on the ports.
pub(super) const FAN_CHART: [u16; 75] = [
    3210, 3200, 3190, 3181, 3170, 3159, 3146, 3133, 3125, 3104, 3099, 3088, 3075, 3063, 3050, 3034,
    3023, 3012, 2999, 2984, 2968, 2952, 2940, 2921, 2904, 2886, 2872, 2852, 2837, 2816, 2798, 2783,
    2761, 2745, 2729, 2700, 2684, 2666, 2635, 2624, 2603, 2580, 2558, 2538, 2515, 2492, 2472, 2449,
    2427, 2404, 2383, 2363, 2338, 2311, 2290, 2264, 2241, 2217, 2194, 2168, 2143, 2115, 2093, 2066,
    2042, 2020, 1998, 1976, 1947, 1927, 1902, 1876, 1853, 1828, 1803,
];

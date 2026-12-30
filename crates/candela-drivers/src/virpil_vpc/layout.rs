//! What a VPC device is and where its LEDs sit: recognising the model from its
//! USB strings (section 2.2) and ids (2.3), and the LED maps of section 9.

use candela_core::{ZoneInfo, ZoneLayout};

/// Vendor id of every VPC device Candela opens (section 2.1).
pub(super) const VIRPIL: u16 = 0x3344;
/// The settings and LED collection (section 2.1).
pub(super) const PAGE_VENDOR: u16 = 0xFF00;
pub(super) const USAGE_LEDS: u16 = 0x01;

/// Byte 1 of the LED report (section 4): which LEDs it sets.
pub(super) const GROUP_HAND_BACK: u8 = 0x64;
/// A one-colour grip's LED on older firmware, every LED of the device on newer
/// firmware: the same for a stick base, whose only LEDs are the grip's (section 4).
pub(super) const GROUP_GRIP: u8 = 0x65;
/// The device's own LEDs (throttles, panels).
pub(super) const GROUP_ON_BOARD: u8 = 0x66;
/// The first slave group: a panel chained to the OUT/AUX port, or on newer firmware
/// board 1 (a grip on a board port).
pub(super) const GROUP_BOARD_1: u8 = 0x67;
/// The Alpha Prime's extended grip LEDs on older firmware, slave board 2 on newer.
pub(super) const GROUP_EXTENDED: u8 = 0x68;

/// The firmware date from which Candela takes byte 1 in its newer meaning
/// (section 4): 0x65 every LED, 0x67 and 0x68 slave boards 1 and 2, a grip of
/// several LEDs being one of them. Section 4 knows no firm boundary (question 1):
/// this is the one date a source ties to a change, VIRPIL's renumbering of its
/// LED numbers with firmware and software 20261027 (CL), and the newer grouping
/// was seen on firmware of 2026 (VP, SP). A builder's choice, recorded under
/// question 2: earlier firmware may use the newer meanings already, which is why
/// the device's notes say how to switch.
pub(super) const NEWER_FROM: &str = "20261027";

/// Which meaning of byte 1 (section 4) Candela takes a device's firmware for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Firmware {
    /// Dated before [`NEWER_FROM`]: 0x65 the one-colour grip LEDs, 0x68 the
    /// Alpha Prime's extended LEDs (slots 1 to 10).
    Older,
    /// Dated [`NEWER_FROM`] or later: 0x65 every LED, 0x67 and 0x68 slave boards
    /// 1 and 2 (slots 1 to 20 each).
    Newer,
    /// No date in the USB strings.
    Unknown,
}

impl Firmware {
    /// From the date [`firmware_date`] found (YYYYMMDD).
    pub(super) fn of(date: Option<&str>) -> Firmware {
        match date {
            Some(d) if d.len() == 8 && d >= NEWER_FROM => Firmware::Newer,
            Some(d) if d.len() == 8 => Firmware::Older,
            _ => Firmware::Unknown,
        }
    }
}

/// The most slots each group takes (sections 4 and 11): one for the grip group,
/// 20 for the on-board and slave groups; for 0x68 10 (older firmware's extended
/// grip group, in the vendor's manual) unless the firmware is newer, where it is
/// slave board 2 with 20 (section 4's second table, and 7's identify step).
pub(super) const fn slots_of(group: u8, firmware: Firmware) -> usize {
    match group {
        GROUP_GRIP => 1,
        GROUP_ON_BOARD | GROUP_BOARD_1 => 20,
        GROUP_EXTENDED => match firmware {
            Firmware::Newer => 20,
            Firmware::Older | Firmware::Unknown => 10,
        },
        _ => 0,
    }
}

/// An LED of a map: its name and where it sits, in percent of the panel's face (x
/// to the right, y down), as section 9 gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Led {
    pub name: &'static str,
    pub at: (u8, u8),
}

const fn led(name: &'static str, x: u8, y: u8) -> Led {
    Led { name, at: (x, y) }
}

/// Section 9.3: the MongoosT-50CM3 throttle's six button LEDs, slots 1 to 6.
const THROTTLE: [Led; 6] = [
    led("B1", 29, 53),
    led("B2", 43, 53),
    led("B3", 58, 54),
    led("B4", 28, 67),
    led("B5", 42, 68),
    led("B6", 58, 68),
];

/// Section 9.4: Control Panel #1, slots 1 to 12.
const PANEL_1: [Led; 12] = [
    led("B10", 52, 25),
    led("B11", 68, 25),
    led("B12", 83, 25),
    led("B7", 51, 11),
    led("B8", 67, 11),
    led("B9", 83, 11),
    led("B6", 34, 88),
    led("B4", 34, 75),
    led("B2", 33, 63),
    led("B5", 18, 89),
    led("B3", 18, 76),
    led("B1", 17, 63),
];

/// Section 9.5: Control Panel #2, slots 1 to 17.
const PANEL_2: [Led; 17] = [
    led("B2", 48, 11),
    led("B1", 34, 11),
    led("B4", 48, 24),
    led("B3", 34, 24),
    led("Top indicator", 41, 33),
    led("Centre indicator", 41, 40),
    led("Left flap indicator", 30, 44),
    led("Gear left", 36, 47),
    led("Gear nose", 41, 46),
    led("Gear right", 47, 47),
    led("Right flap indicator", 52, 44),
    led("B10", 81, 89),
    led("B8", 81, 76),
    led("B6", 81, 63),
    led("B9", 64, 89),
    led("B7", 64, 76),
    led("B5", 64, 63),
];

/// Section 9.6: the SharKa-50 panel, slots 1 to 10 (the description gives it by
/// block; here in slot order, as the report takes it).
const SHARKA: [Led; 10] = [
    led("RST", 52, 64),
    led("B5", 65, 64),
    led("B6", 77, 63),
    led("DIR", 89, 63),
    led("B8", 77, 75),
    led("B7", 66, 76),
    led("B3", 16, 53),
    led("B1", 15, 41),
    led("B2", 27, 41),
    led("B4", 29, 53),
];

/// What a VPC device is, for its LEDs. Each has one LED map; a panel chained to
/// the OUT/AUX port is chosen apart ([`Panel`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Model {
    /// A stick base with a one-LED grip (Constellation Alpha, WarBRD grip): group
    /// 0x65, slot 1 (section 9.1).
    Stick,
    /// A stick base whose grip has several LEDs (the Alpha Prime, the AeroMax,
    /// and on newer firmware a grip set up as a board): the slots of group 0x67
    /// or 0x68 in a row, in an order nobody has published (sections 4 and 9.2,
    /// questions 2 and 15), mapped with the LED walk.
    GripLeds,
    /// A MongoosT-50CM2 or CM3 throttle: six button LEDs (section 9.3).
    Throttle,
    PanelOne,
    PanelTwo,
    SharKa,
    /// Unknown: the on-board group's 20 slots, in slot order.
    OnBoard,
}

impl Model {
    pub(super) const ALL: [Model; 7] = [
        Model::Stick,
        Model::GripLeds,
        Model::Throttle,
        Model::PanelOne,
        Model::PanelTwo,
        Model::SharKa,
        Model::OnBoard,
    ];

    /// Its name in the layout choice.
    pub(super) fn label(self) -> &'static str {
        match self {
            Model::Stick => "Stick with a one-LED grip (Constellation Alpha, WarBRD)",
            Model::GripLeds => "Stick with a grip of several LEDs (Alpha Prime, AeroMax, others)",
            Model::Throttle => "MongoosT-50CM2 or CM3 throttle",
            Model::PanelOne => "Control Panel #1",
            Model::PanelTwo => "Control Panel #2",
            Model::SharKa => "SharKa-50 panel",
            Model::OnBoard => "Other: on-board LEDs 1 to 20",
        }
    }

    /// The model a layout choice names, saved names of earlier versions included
    /// ([`OLD_PRIME_LABEL`]).
    pub(super) fn from_label(label: &str) -> Option<Model> {
        if label == OLD_PRIME_LABEL {
            return Some(Model::GripLeds);
        }
        Model::ALL.into_iter().find(|m| m.label() == label)
    }
}

/// What [`Model::GripLeds`] was called before it took every grip of several LEDs:
/// saved choices with this name still pick it.
pub(super) const OLD_PRIME_LABEL: &str = "Stick with an Alpha Prime grip";

/// A panel on the OUT/AUX port of another device, lit through that device's
/// collection in the slave group 0x67 with its own slot numbers (sections 3 and
/// 9.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Panel {
    None,
    One,
    Two,
    SharKa,
    /// Unknown: the slave group's 20 slots, in slot order.
    Other,
}

impl Panel {
    pub(super) const ALL: [Panel; 5] = [
        Panel::None,
        Panel::One,
        Panel::Two,
        Panel::SharKa,
        Panel::Other,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Panel::None => "None",
            Panel::One => "Control Panel #1",
            Panel::Two => "Control Panel #2",
            Panel::SharKa => "SharKa-50 panel",
            Panel::Other => "Other panel: LEDs 1 to 20",
        }
    }

    pub(super) fn from_label(label: &str) -> Option<Panel> {
        Panel::ALL.into_iter().find(|p| p.label() == label)
    }
}

/// How sure Candela is of a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Certainty {
    /// Its product string or USB id names a model of section 2.3 with a map.
    Known,
    /// A model whose map section 9 marks as unverified (the VMAX Prime throttle's
    /// keypad, Control Panel #3) or doesn't have (a throttle that isn't a CM2 or
    /// CM3): what the note says.
    Guessed(&'static str),
    /// Nothing names it: the generic on-board list.
    Unknown,
}

/// What [`recognise`] makes of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Recognised {
    Lit(Model, Certainty),
    /// Pedals: no LEDs known, not opened (section 1).
    Pedals,
}

/// The model from the product string (without the firmware date, section 2.2),
/// failing that from the USB product id (section 2.3), else unknown. Both can be
/// changed by the user, so they are hints (section 2.1): the user can pick another
/// layout. A stick base gets the one-LED grip on older firmware or when the date
/// is unknown, and the grip of several LEDs on newer firmware ([`NEWER_FROM`]),
/// where a grip of several LEDs is a slave board and 0x65 paints every LED.
pub(super) fn recognise(product: &str, pid: u16, firmware: Firmware) -> Recognised {
    let p = product.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| p.contains(w));
    use Certainty::{Guessed, Known};
    let lit = |m, c| Recognised::Lit(m, c);
    let stick = match firmware {
        Firmware::Newer => Model::GripLeds,
        Firmware::Older | Firmware::Unknown => Model::Stick,
    };
    if has(&["pedal"]) {
        return Recognised::Pedals;
    }
    if has(&["alpha prime"]) {
        return lit(Model::GripLeds, Known);
    }
    if has(&["sharka"]) {
        return lit(Model::SharKa, Known);
    }
    if has(&["panel #1", "panel 1"]) {
        return lit(Model::PanelOne, Known);
    }
    if has(&["panel #2", "panel 2"]) {
        return lit(Model::PanelTwo, Known);
    }
    if has(&["panel #3", "panel 3"]) {
        return lit(Model::OnBoard, Guessed(PANEL_3_NOTE));
    }
    // The AeroMax's grip sits on slave board 1 on new firmware, with no map known
    // (section 2.3, question 15): a grip of several LEDs.
    if has(&["aeromax"]) {
        return lit(Model::GripLeds, Known);
    }
    // "L-VPC Stick MT-50CM3" is a stick on a throttle-named base: "stick" first.
    if has(&["stick", "constellation alpha", "warbrd"]) {
        return lit(stick, Known);
    }
    if has(&["vmax"]) {
        return lit(Model::Throttle, Guessed(VMAX_NOTE));
    }
    if has(&["throttle", "mongoost-50cm", "mt-50cm", "mt-50 cm"]) {
        // Only the CM2 and CM3 have a known map (9.3); others share the name.
        let mapped = has(&["cm2", "cm3"])
            || (!has(&["cm4"])
                && matches!(pid, 0x8193 | 0x0194 | 0x8194 | 0x0197 | 0x4198 | 0x0198));
        let certainty = if mapped { Known } else { Guessed(THROTTLE_NOTE) };
        return lit(Model::Throttle, certainty);
    }
    match pid {
        0x40CC | 0x40CB | 0x80CB | 0xC0CB | 0x80CC | 0x412F | 0x4130 | 0x4138 | 0x812C
        | 0x838F => lit(stick, Known),
        0x40D4 => lit(Model::GripLeds, Known),
        0x8193 | 0x0194 | 0x8194 | 0x0197 | 0x4198 | 0x0198 => lit(Model::Throttle, Known),
        0x8196 => lit(Model::Throttle, Guessed(VMAX_NOTE)),
        0x0259 | 0x8259 => lit(Model::PanelOne, Known),
        0x025B | 0x825B | 0x425A => lit(Model::PanelTwo, Known),
        0x025D | 0x825D => lit(Model::SharKa, Known),
        0x01F8 => Recognised::Pedals,
        _ => lit(Model::OnBoard, Certainty::Unknown),
    }
}

pub(super) const VMAX_NOTE: &str = "The VMAX Prime throttle's LED map is a guess: its six \
    keypad buttons as slots 1 to 6, in the CM3 throttle's order (unverified). Check it \
    with the LED walk in LED layout.";

pub(super) const THROTTLE_NOTE: &str = "This throttle's LED map is a guess: the CM3 \
    throttle's six button LEDs as slots 1 to 6. Check it with the LED walk in LED layout.";

pub(super) const PANEL_3_NOTE: &str = "Control Panel #3's LEDs aren't confirmed: it is \
    shown as the on-board LEDs 1 to 20 in slot order. Find which is which with the LED \
    walk in LED layout.";

/// The firmware date in the USB strings (section 2.2): "VIRPIL Controls 20260105"
/// on current firmware, "ATMEL/VIRPIL/200325" (YYMMDD) on old firmware, written
/// out as YYYYMMDD. Which string carries it isn't known, so both are searched.
pub(super) fn firmware_date(strings: &[&str]) -> Option<String> {
    let runs = || {
        strings.iter().flat_map(|s| {
            s.split(|c: char| !c.is_ascii_digit())
                .filter(|run| !run.is_empty())
        })
    };
    let plausible = |date: &str| {
        let month: u8 = date[4..6].parse().unwrap_or(0);
        let day: u8 = date[6..8].parse().unwrap_or(0);
        date.starts_with("20") && (1..=12).contains(&month) && (1..=31).contains(&day)
    };
    runs()
        .find(|run| run.len() == 8 && plausible(run))
        .map(str::to_string)
        .or_else(|| {
            runs()
                .filter(|run| run.len() == 6)
                .map(|run| format!("20{run}"))
                .find(|date| plausible(date))
        })
}

/// Which hand a device is for, by its product string's prefix (section 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hand {
    Left,
    Right,
}

pub(super) fn hand(product: &str) -> Option<Hand> {
    let p = product.trim_start().to_ascii_uppercase();
    if p.starts_with("L-") || p.starts_with("LEFT ") {
        Some(Hand::Left)
    } else if p.starts_with("R-") {
        Some(Hand::Right)
    } else {
        None
    }
}

/// The product string without the maker's name and the firmware date that current
/// firmware may put in it (section 2.2): "R-VPC Stick WarBRD".
pub(super) fn product_name(product: &str) -> String {
    let mut words: Vec<&str> = product.split_whitespace().collect();
    if words.len() >= 2
        && words[0].eq_ignore_ascii_case("virpil")
        && words[1].eq_ignore_ascii_case("controls")
    {
        words.drain(..2);
    }
    if words
        .first()
        .is_some_and(|w| w.len() >= 6 && w.chars().all(|c| c.is_ascii_digit()))
    {
        words.remove(0);
    }
    words.join(" ")
}

/// One zone: a group and its slots 1 to `leds.len()`, LED `i` in slot `i + 1`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Lane {
    pub group: u8,
    pub zone: ZoneInfo,
}

impl Lane {
    pub(super) fn slots(&self) -> usize {
        self.zone.led_count
    }
}

/// A zone of LEDs with names and positions from a map.
fn mapped(name: &str, group: u8, leds: &[Led]) -> Lane {
    let points = leds
        .iter()
        .map(|l| [f32::from(l.at.0) / 100.0, f32::from(l.at.1) / 100.0])
        .collect();
    let mut zone = ZoneInfo::new(name, leds.len(), ZoneLayout::Points { points });
    zone.led_names = leds.iter().map(|l| l.name.to_string()).collect();
    Lane { group, zone }
}

/// A zone of `count` slots in a row, named by slot: no map known.
fn listed(name: &str, group: u8, count: usize) -> Lane {
    let mut zone = ZoneInfo::new(name, count, ZoneLayout::Linear);
    zone.led_names = (1..=count).map(|s| format!("Slot {s}")).collect();
    Lane { group, zone }
}

/// The zone name of a grip of several LEDs: it says that the order isn't
/// confirmed.
pub(super) const GRIP_ZONE: &str = "Grip LEDs (order unconfirmed)";

/// The group a grip of several LEDs is tried in first: slave board 1 (0x67),
/// where newer firmware puts a grip on a board port (section 4) and where the
/// AeroMax's grip is (2.3); only on firmware known to be older, an Alpha Prime
/// starts in its extended group 0x68 (9.2). The user can pick the other.
pub(super) fn first_grip_group(product: &str, firmware: Firmware) -> u8 {
    let prime = product.to_ascii_lowercase().contains("alpha prime");
    if prime && firmware == Firmware::Older {
        GROUP_EXTENDED
    } else {
        GROUP_BOARD_1
    }
}

/// The zones of a model, then of a chained panel. `grip` turns a one-LED grip off
/// (on newer firmware its report paints every LED, a chained panel's too), and
/// `grip_command` is the group its slot 1 is sent in: [`GROUP_GRIP`], or
/// [`GROUP_BOARD_1`] as the grip command of 2026 firmware (section 4, question
/// 17); `grip_group` is the group a grip of several LEDs is tried in, and
/// `firmware` says how many slots that group has. A chained panel in the group the
/// grip's LEDs use is left out ([`chained_conflict`]).
pub(super) fn lanes(
    model: Model,
    panel: Panel,
    grip: bool,
    grip_command: u8,
    grip_group: u8,
    firmware: Firmware,
) -> Vec<Lane> {
    let mut out = Vec::new();
    match model {
        Model::Stick => {
            if grip {
                let mut zone = ZoneInfo::new("Grip", 1, ZoneLayout::Single);
                zone.led_names = vec!["Grip LED".into()];
                out.push(Lane {
                    group: grip_command,
                    zone,
                });
            }
        }
        Model::GripLeds => {
            out.push(listed(GRIP_ZONE, grip_group, slots_of(grip_group, firmware)))
        }
        Model::Throttle => out.push(mapped("Buttons", GROUP_ON_BOARD, &THROTTLE)),
        Model::PanelOne => out.push(mapped("Panel", GROUP_ON_BOARD, &PANEL_1)),
        Model::PanelTwo => out.push(mapped("Panel", GROUP_ON_BOARD, &PANEL_2)),
        Model::SharKa => out.push(mapped("Panel", GROUP_ON_BOARD, &SHARKA)),
        Model::OnBoard => out.push(listed("On-board LEDs", GROUP_ON_BOARD, 20)),
    }
    if !chained_conflict(model, panel, grip, grip_command, grip_group) {
        let name = format!("Chained {}", panel.label());
        match panel {
            Panel::None => {}
            Panel::One => out.push(mapped(&name, GROUP_BOARD_1, &PANEL_1)),
            Panel::Two => out.push(mapped(&name, GROUP_BOARD_1, &PANEL_2)),
            Panel::SharKa => out.push(mapped(&name, GROUP_BOARD_1, &SHARKA)),
            Panel::Other => out.push(listed("Chained panel", GROUP_BOARD_1, 20)),
        }
    }
    out
}

/// A chained panel can't share the slave group with grip LEDs tried there, a
/// one-LED grip sent as group 0x67 among them.
pub(super) fn chained_conflict(
    model: Model,
    panel: Panel,
    grip: bool,
    grip_command: u8,
    grip_group: u8,
) -> bool {
    let in_board_1 = match model {
        Model::GripLeds => grip_group == GROUP_BOARD_1,
        Model::Stick => grip && grip_command == GROUP_BOARD_1,
        _ => false,
    };
    panel != Panel::None && in_board_1
}

//! The devices this driver knows (section 2 of the description), how each one is
//! reached and lit, and the detection entries made from them.
//!
//! Every entry names the USB interface only. Which collection of that interface
//! is opened, and so which protocol it gets, is decided in `open` from the usage
//! pages the interface has (section 7.1), never from the id alone.

use super::keys::{Board, GKeys, Map, Shape};
use super::{DRIVER, VID};
use crate::SupportedDevice;

/// What a device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Keyboard,
    Mouse,
    Mousemat,
    Stand,
    Headset,
    /// A first-generation receiver: the devices behind it are its members.
    Receiver,
}

/// The older protocol's variants (section 2: OK, OK9, OKm, OK3, OM, OP, OW).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Older {
    /// OK: three full-colour planes (4.3).
    Full,
    /// OK9: one 9-bit buffer (4.3).
    Nine,
    /// OKm: the red plane only (4.3).
    Red,
    /// OK9 on a board with red LEDs only (the 3-bit Strafe, 2.1).
    NineRed,
    /// OK3: the K55 RGB's three zones (4.3).
    Zones3,
    /// OM: mouse zones by number, these ones in every frame (4.3).
    Mouse(&'static [u8]),
    /// OP: a mousemat or the stand, this many colours (4.3).
    Pad(u8),
    /// OW: an older wireless device, battery only in this version (7.5).
    Wireless,
}

/// What a device shows, in the order of its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lights {
    /// Nothing this driver drives: battery only.
    None,
    /// Per key, on the older key map (section 9.1).
    OlderKeys(Board),
    /// Per key, on the newer key map (9.2). `slots` is the LED slot count of
    /// section 2.5; `None` where it isn't known (9.2's rule then applies).
    NewerKeys { shape: Shape, slots: Option<u16> },
    /// Per key, on a board whose key set section 2.12 gives, with `slots` LED slots.
    MappedKeys { map: Map, slots: u16 },
    /// LEDs by name, in frame order.
    Leds(&'static [&'static str]),
    /// LEDs by name, and more slots in the frame than the device has zones (it takes
    /// frames of `slots`). Which slot is spare isn't known, so those past the names
    /// get the last one's colour rather than none.
    Padded {
        names: &'static [&'static str],
        slots: u16,
    },
    /// LEDs by name, and after them the microphone's mute light, which Candela never
    /// colours: red while the microphone is muted, off otherwise (7.9).
    WithMuteLight(&'static [&'static str]),
    /// Older mice: the zone numbers it has (4.3) and their names.
    Zones(&'static [(u8, &'static str)]),
}

/// How the messages of a keyboard of section 2.12 begin (its framing column, 4.9,
/// 7.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Head {
    /// The short head of 4.4.
    Short,
    /// The long head of 4.9, on session 00 unless the board asks for one.
    Long,
    /// The long head, with a session started first.
    LongWithSession,
    /// The sources disagree: asked with reads, the long head first.
    Unsure,
}

/// How a device is reached (section 2's interface and variant columns).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Link {
    /// Older protocol on the FFC2 collection of `interface` (O1, O0).
    Older { interface: i32, variant: Older },
    /// Newer protocol on the FF42 collection of interface 1 (N1), on the device's
    /// own USB connection; `resource` where section 2 names one.
    Newer { resource: Option<u8> },
    /// A keyboard of section 2.12 on its cable: newer messages with the head `head`
    /// on the FF42:0001 collection, lighting on resource 22 through handle 1.
    /// `interface` is the number 2.12 gives; the collection is found by its usage,
    /// not by that number.
    Board { interface: i32, head: Head },
    /// One id, two protocols (section 2.11): FFC2 gives `older` with
    /// `older_lights`, FF42 the newer protocol with the model's `lights`.
    Either { older: Older, older_lights: Lights },
    /// A first-generation receiver (2.7, NR) on the FF42 collection of interface 1.
    Receiver,
    /// Newer messages inside report 02 (3.4, NH): the headset on its cable, or its
    /// receiver (`receiver`), whose one member is the headset the model describes.
    /// `interface` is the number section 2 gives; the interface is found by its
    /// FF42:0001 and FF42:0002 collections, not by that number (corsair-headsets.md
    /// 2.1). `audio`: what the headset has besides lighting and battery.
    Report02 {
        interface: i32,
        receiver: bool,
        resource: Option<u8>,
        audio: Audio,
    },
    /// Void-family reports (4.8, VF) on the FFC5 collection (usage 01) of
    /// interface 3, with `leds` lit LEDs (0: battery only).
    Void { leds: u8, battery: bool },
}

/// What a headset on the newer protocol has besides lighting and the battery
/// (corsair-headsets.md 1.3, 2.1, 4.2, 7.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Audio {
    /// The property its microphone mute is read from (A6 or 8E, 4.2), for the
    /// status sensor; `None` where it has none.
    pub mute: Option<u8>,
    /// Sidetone (46, 47) and the auto-off timer (0D, 0E) as settings: the
    /// Virtuoso RGB Wireless XT only (1.2).
    pub settings: bool,
    /// On its cable, the prefix it answers on (7.4): 08 for the XT, 09 for the
    /// SE; `None` where no source says, and the cable is asked (09 first).
    pub cable: Option<u8>,
}

/// No mute property, no settings, its cable's prefix unknown.
const PLAIN: Audio = Audio {
    mute: None,
    settings: false,
    cable: None,
};
/// Mute in property A6 (4.2).
const MUTE_A6: Audio = Audio {
    mute: Some(0xA6),
    ..PLAIN
};
/// The XT: mute in 8E, sidetone and the timer, prefix 08 on its cable.
const XT: Audio = Audio {
    mute: Some(0x8E),
    settings: true,
    cable: Some(0x08),
};
/// The SE: no mute property, prefix 09 on its cable.
const SE: Audio = Audio {
    cable: Some(0x09),
    ..PLAIN
};

/// One product id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Model {
    pub pid: u16,
    /// As the hardware list shows it.
    pub name: &'static str,
    pub kind: Kind,
    pub link: Link,
    /// What it shows; for a headset receiver, the headset's lights.
    pub lights: Lights,
    /// +S: the special-key step at start (7.2).
    pub special: bool,
    /// Runs on a battery, whose level is read (section 10).
    pub wireless: bool,
}

impl Model {
    /// The USB interface section 2 names.
    pub const fn interface(&self) -> i32 {
        match self.link {
            Link::Older { interface, .. }
            | Link::Report02 { interface, .. }
            | Link::Board { interface, .. } => interface,
            Link::Newer { .. } | Link::Either { .. } | Link::Receiver => 1,
            Link::Void { .. } => 3,
        }
    }

    const fn entry(&self) -> SupportedDevice {
        SupportedDevice {
            driver: DRIVER,
            vendor: "Corsair",
            name: self.name,
            vid: VID,
            pid: Some(self.pid),
            // A headset's interface is the one with the FF42 pair, whatever its
            // number (corsair-headsets.md 2.1), and a keyboard's of 2.12 the one with
            // FF42:0001: `open` looks at all of them.
            interface: match self.link {
                Link::Report02 { .. } | Link::Board { .. } => None,
                _ => Some(self.interface()),
            },
            // `open` looks at the collections of the interface itself (7.1).
            usage_page: None,
            usage: None,
            collection: None,
            experimental: true,
        }
    }

    /// Its name without a "(receiver)" note: what the device behind it is called.
    pub fn device_name(&self) -> &'static str {
        match self.name.find(" (") {
            Some(at) if self.name[at..].contains("receiver") => &self.name[..at],
            _ => self.name,
        }
    }

    /// Whether this id is a receiver of section 2.7 or a headset receiver.
    pub fn is_receiver(&self) -> bool {
        matches!(
            self.link,
            Link::Receiver | Link::Report02 { receiver: true, .. }
        )
    }
}

/// The product ids of section 2.10's ranges: coolers and hubs (the Commander Pro
/// `0c10` among them), power supplies, OEM hubs and screens.
pub(super) const NEVER: [(u16, u16); 3] = [(0x0C00, 0x0CFF), (0x1C00, 0x1CFF), (0x1D00, 0x1DFF)];

/// Ids the description names but leaves closed: the second-generation receivers
/// (2.7) with everything that connects through them, on its cable too (the end of
/// 2.12), and every device of section 2.9.
pub(crate) const CLOSED: &[u16] = &[
    0x2B1B, 0x2B42, 0x2B3C, // second-generation Slipstream receivers
    // What is behind them: VANGUARD 96 WIRELESS, AIR 99 and PRO 60 WIRELESS, the
    // NIGHTSWORD V2, the SABRE V3 PRO family, the HARPOON V2 WIRELESS and its
    // wired model.
    0x2B0F, 0x2B21, 0x2B30, 0x2B1C, 0x2B3F, 0x2B40, 0x2B41, 0x2B43, 0x2B44, 0x2B45, 0x2B2E, 0x2B33,
    0x2B03, 0x1BF2, 0x1B94, 0x2B28, 0x2B29, 0x2B25, 0x2B2A, 0x2B34,
    0x2B35, // mice without lighting
    0x1B8E, // iCUE NEXUS
    0x1B07, 0x1B09, 0x1B02, 0x1B08, 0x1B06, // first generation, control transfers
    // corsair-headsets.md 2.2: the HS35 v3 (another protocol, with a bootloader
    // command), the HS55 Wireless and HS70 Bluetooth (protocols unknown), the
    // Void PRO Wireless headset's own cable, and the ids 8 above the usual one
    // (2.3: a receiver with no headset linked, or a headset on its cable while
    // switched to wireless).
    0x2A13, 0x2A14, 0x0A8F, 0x0A61, 0x0A13, 0x0A45, 0x0A46, 0x0A49, 0x0A4A,
];

/// Other makers' ids corsair-headsets.md 2.2 says these headsets show, never to
/// be taken for one: a MediaTek radio chip (an HS80 MAX receiver plugged in
/// again), a Sinowealth id next to a wired Virtuoso SE, and the HS35 v3's
/// bootloader.
pub(crate) const FOREIGN: &[(u16, u16)] = &[(0x0E8D, 0x0003), (0x258A, 0x002A), (0x10D6, 0x10D6)];

/// Whether `vid:pid` is one this driver must never open (section 2.10, 2.7, 2.9;
/// corsair-headsets.md 2.2), whatever matched it: a device rule can hand any id
/// to a driver.
pub(super) fn never_opened(vid: u16, pid: u16) -> bool {
    FOREIGN.contains(&(vid, pid))
        || vid == VID
            && (NEVER.iter().any(|&(lo, hi)| (lo..=hi).contains(&pid)) || CLOSED.contains(&pid))
}

/// The Scimitars, mice with twelve more buttons on their side.
pub(super) fn has_side_buttons(pid: u16) -> bool {
    matches!(pid, 0x1B1E | 0x1B3E | 0x1B8B)
}

/// The model with product id `pid`.
pub(super) fn find(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.pid == pid)
}

/// The model with product id `pid` for a device a rule opened like it (its own ids
/// aren't the entry's): without the settings a headset keeps, the XT's sidetone and
/// auto-off (corsair-headsets.md 1.2). Its lighting and readings stay.
pub(super) fn find_for_rule(pid: u16) -> Option<&'static Model> {
    FOR_RULES.iter().find(|m| m.pid == pid)
}

/// [`MODELS`] as [`find_for_rule`] gives them.
static FOR_RULES: [Model; MODELS.len()] = without_settings::<{ MODELS.len() }>();

const fn without_settings<const N: usize>() -> [Model; N] {
    let mut out = [MODELS[0]; N];
    let mut i = 0;
    while i < N {
        out[i] = MODELS[i];
        if let Link::Report02 { interface, receiver, resource, audio } = MODELS[i].link {
            let audio = Audio { settings: false, ..audio };
            out[i].link = Link::Report02 { interface, receiver, resource, audio };
        }
        i += 1;
    }
    out
}

/// The model of a device found behind a Slipstream receiver (its product id read
/// through the slot, section 7.8): a wireless device on the newer protocol.
pub(super) fn member(pid: u16) -> Option<&'static Model> {
    find(pid).filter(|m| m.wireless && matches!(m.link, Link::Newer { .. } | Link::Either { .. }))
}

/// Detection entries, one per model.
pub const SUPPORTED: &[SupportedDevice] = &entries::<{ MODELS.len() }>();

const fn entries<const N: usize>() -> [SupportedDevice; N] {
    let mut out = [MODELS[0].entry(); N];
    let mut i = 0;
    while i < N {
        out[i] = MODELS[i].entry();
        i += 1;
    }
    out
}

// ---- Boards of section 9.1 ----

const COMMON: Board = Board {
    keypad: true,
    media: true,
    g_keys: GKeys::None,
    logos: false,
    profile: false,
    bar: false,
    strafe: false,
};
/// The K65 boards: no keypad, no media keys, volume keys at Stop and Previous.
const K65: Board = Board {
    keypad: false,
    media: false,
    ..COMMON
};
const MK2: Board = Board {
    logos: true,
    profile: true,
    ..COMMON
};
const LUX: Board = Board {
    logos: true,
    ..COMMON
};
const K95: Board = Board {
    g_keys: GKeys::K95,
    ..COMMON
};
const PLATINUM: Board = Board {
    g_keys: GKeys::Platinum,
    profile: true,
    bar: true,
    ..COMMON
};
const STRAFE: Board = Board {
    strafe: true,
    ..COMMON
};

// ---- Older mice (2.2): zones sent and zones shown ----

const SIX: &[u8] = &[1, 2, 3, 4, 5, 6];
const GLAIVE_SENT: &[u8] = &[1, 2, 6];
const Z_ALL: &[(u8, &str)] = &[
    (1, "Front"),
    (2, "Logo"),
    (3, "DPI indicator"),
    (4, "Wheel"),
    (5, "Thumb"),
    (6, "Side"),
];
const Z_M65_PRO: &[(u8, &str)] = &[(1, "Front"), (2, "Logo"), (4, "Wheel"), (6, "Side")];
const Z_LOGO_DPI_WHEEL: &[(u8, &str)] = &[(2, "Logo"), (3, "DPI indicator"), (4, "Wheel")];
const Z_SABRE: &[(u8, &str)] = &[
    (1, "Underglow"),
    (2, "Logo"),
    (3, "DPI indicator"),
    (4, "Wheel"),
];
const Z_SCIMITAR: &[(u8, &str)] = &[
    (1, "Front"),
    (2, "Logo"),
    (3, "DPI indicator"),
    (4, "Wheel"),
    (6, "Side"),
];
const Z_HARPOON_PRO: &[(u8, &str)] = &[(3, "Logo")];
const Z_GLAIVE: &[(u8, &str)] = &[(1, "Front"), (2, "Logo"), (6, "Side")];

// ---- LED lists (2.3, 2.5, 2.6, 2.8) ----

/// In the order of the frame; where they sit round the pad isn't known (question 6).
const POLARIS: &[&str] = &[
    "Zone 1", "Zone 2", "Zone 3", "Zone 4", "Zone 5", "Zone 6", "Zone 7", "Zone 8", "Zone 9",
    "Zone 10", "Zone 11", "Zone 12", "Zone 13", "Zone 14", "Zone 15",
];
/// In message order: the logo is LED 4, between base LEDs 0–3 and 5–8 (2.3).
const ST100: &[&str] = &[
    "Base 1", "Base 2", "Base 3", "Base 4", "Logo", "Base 5", "Base 6", "Base 7", "Base 8",
];
const K55_ZONES: &[&str] = &["Left", "Middle", "Right"];
/// Corsair sells it with five zones; its frame has six slots.
const K55_PRO: Lights = Lights::Padded {
    names: &["Zone 1", "Zone 2", "Zone 3", "Zone 4", "Zone 5"],
    slots: 6,
};
const LED_1: &[&str] = &["LED"];
const LEDS: &[&str] = &[
    "LED 1", "LED 2", "LED 3", "LED 4", "LED 5", "LED 6", "LED 7", "LED 8", "LED 9", "LED 10",
    "LED 11", "LED 12", "LED 13", "LED 14", "LED 15",
];
const M55: &[&str] = &["Middle button", "Logo"];
const M65_ULTRA: &[&str] = &["Logo", "Wheel", "Indicator"];
const LOGO_DPI: &[&str] = &["Logo", "DPI indicator"];
const LOGO_WHEEL: &[&str] = &["Logo", "Wheel"];
const LOGO_UNDERSIDE: &[&str] = &["Logo", "Underside"];
const WHEEL_DPI: &[&str] = &["Wheel", "DPI indicator"];
/// Corsair sells it with three zones; its frame has six slots.
const IRONCLAW: Lights = Lights::Padded {
    names: &["Logo", "Wheel", "Buttons"],
    slots: 6,
};
const HARPOON: &[&str] = &["Indicator", "Logo"];
const DARK_CORE_PRO: &[&str] = &[
    "Wheel",
    "Side button 1",
    "Side button 2",
    "Side button 3",
    "Side button 4",
    "Back left",
    "Logo",
    "Back right",
    "DPI and status 1",
    "DPI and status 2",
    "DPI and status 3",
    "DPI and status 4",
];
const SCIMITAR_ELITE: &[&str] = &["Logo", "Wheel", "Front right", "Side keys", "Front left"];
const MM700: &[&str] = &["Left", "Right", "Logo"];
/// LED 2 is the microphone light (2.8).
const HS80: &[&str] = &["LED 1", "LED 2", "Microphone light"];
const EARCUPS: &[&str] = &["Left earcup", "Right earcup"];
const LOGO: &[&str] = &["Logo"];
/// The Void v2 headsets: LED 0 the upper, 1 the lower light (2.8).
const VOID_V2: &[&str] = &["Upper light", "Lower light"];

const fn leds(n: usize) -> Lights {
    Lights::Leds(LEDS.split_at(n).0)
}

// ---- Constructors, one per row shape of section 2 ----

const fn older_keyboard(
    pid: u16,
    name: &'static str,
    variant: Older,
    board: Board,
    special: bool,
) -> Model {
    Model {
        pid,
        name,
        kind: Kind::Keyboard,
        link: Link::Older {
            interface: 1,
            variant,
        },
        lights: Lights::OlderKeys(board),
        special,
        wireless: false,
    }
}

const fn older_mouse(
    pid: u16,
    name: &'static str,
    sent: &'static [u8],
    zones: &'static [(u8, &'static str)],
) -> Model {
    Model {
        pid,
        name,
        kind: Kind::Mouse,
        link: Link::Older {
            interface: 1,
            variant: Older::Mouse(sent),
        },
        lights: Lights::Zones(zones),
        special: false,
        wireless: false,
    }
}

const fn older_pad(
    pid: u16,
    name: &'static str,
    kind: Kind,
    names: &'static [&'static str],
) -> Model {
    Model {
        pid,
        name,
        kind,
        link: Link::Older {
            interface: 0,
            variant: Older::Pad(names.len() as u8),
        },
        lights: Lights::Leds(names),
        special: false,
        wireless: false,
    }
}

const fn older_wireless(pid: u16, name: &'static str, kind: Kind) -> Model {
    Model {
        pid,
        name,
        kind,
        link: Link::Older {
            interface: 1,
            variant: Older::Wireless,
        },
        lights: Lights::None,
        special: false,
        wireless: true,
    }
}

const fn newer_keyboard(
    pid: u16,
    name: &'static str,
    resource: Option<u8>,
    shape: Shape,
    slots: Option<u16>,
    wireless: bool,
) -> Model {
    Model {
        pid,
        name,
        kind: Kind::Keyboard,
        link: Link::Newer { resource },
        lights: Lights::NewerKeys { shape, slots },
        special: false,
        wireless,
    }
}

const fn board(
    pid: u16,
    name: &'static str,
    interface: i32,
    head: Head,
    map: Map,
    slots: u16,
) -> Model {
    Model {
        pid,
        name,
        kind: Kind::Keyboard,
        link: Link::Board { interface, head },
        lights: Lights::MappedKeys { map, slots },
        special: false,
        wireless: false,
    }
}

const fn newer(
    pid: u16,
    name: &'static str,
    kind: Kind,
    resource: Option<u8>,
    lights: Lights,
    wireless: bool,
) -> Model {
    Model {
        pid,
        name,
        kind,
        link: Link::Newer { resource },
        lights,
        special: false,
        wireless,
    }
}

const fn receiver(pid: u16, name: &'static str) -> Model {
    Model {
        pid,
        name,
        kind: Kind::Receiver,
        link: Link::Receiver,
        lights: Lights::None,
        special: false,
        wireless: false,
    }
}

const fn headset(
    pid: u16,
    name: &'static str,
    interface: i32,
    receiver: bool,
    resource: Option<u8>,
    lights: Lights,
    audio: Audio,
) -> Model {
    Model {
        pid,
        name,
        kind: Kind::Headset,
        link: Link::Report02 {
            interface,
            receiver,
            resource,
            audio,
        },
        lights,
        special: false,
        wireless: true,
    }
}

const fn void(
    pid: u16,
    name: &'static str,
    names: &'static [&'static str],
    battery: bool,
) -> Model {
    Model {
        pid,
        name,
        kind: Kind::Headset,
        link: Link::Void {
            leds: names.len() as u8,
            battery,
        },
        lights: if names.is_empty() {
            Lights::None
        } else {
            Lights::Leds(names)
        },
        special: false,
        wireless: battery,
    }
}

use Kind::{Keyboard, Mouse, Mousemat, Stand};
use Older::{Full, Nine, NineRed, Red, Zones3};

/// Every product id this driver opens: sections 2.1 to 2.8, without the rows
/// marked "not driven", and without the wired devices whose LED count is unknown
/// or whose lighting no source shows working (question 20): they have no battery
/// to read either. The wireless ones among those are battery only.
pub(super) const MODELS: &[Model] = &[
    // 2.1 Older protocol: keyboards.
    Model {
        lights: Lights::Leds(K55_ZONES),
        ..older_keyboard(0x1B3D, "K55 RGB", Zones3, COMMON, true)
    },
    older_keyboard(0x1B40, "K63", Red, K65, false),
    older_keyboard(0x1B17, "K65 RGB", Nine, K65, false),
    older_keyboard(0x1B37, "K65 LUX RGB", Full, K65, false),
    older_keyboard(0x1B39, "K65 RGB RapidFire", Full, K65, false),
    older_keyboard(0x1B4F, "K68 RGB", Full, COMMON, true),
    older_keyboard(0x1B3F, "K68 (red)", Red, COMMON, false),
    older_keyboard(0x1BA5, "K68 RED SHADOW", Red, COMMON, false),
    older_keyboard(0x1B13, "K70 RGB", Nine, COMMON, false),
    older_keyboard(0x1B33, "K70 LUX RGB", Full, LUX, false),
    older_keyboard(0x1B36, "K70 LUX (red)", Red, COMMON, false),
    older_keyboard(0x1B38, "K70 RGB RapidFire", Full, COMMON, true),
    older_keyboard(0x1B3A, "K70 RapidFire (red)", Red, COMMON, false),
    older_keyboard(0x1B49, "K70 RGB MK.2", Full, MK2, true),
    older_keyboard(0x1B6B, "K70 RGB MK.2 SE", Full, MK2, true),
    older_keyboard(0x1B55, "K70 RGB MK.2 Low Profile", Full, MK2, true),
    Model {
        link: Link::Either {
            older: Full,
            older_lights: Lights::OlderKeys(COMMON),
        },
        ..newer_keyboard(
            0x1BC6,
            "K70 RGB PRO (optomechanical)",
            None,
            Shape::Full,
            None,
            false,
        )
    },
    older_keyboard(0x1B11, "K95 RGB", Nine, K95, false),
    older_keyboard(0x1B2D, "K95 RGB Platinum", Full, PLATINUM, true),
    older_keyboard(0x1B82, "K95 RGB Platinum SE", Full, COMMON, false),
    older_keyboard(0x1B20, "Strafe RGB", Full, STRAFE, false),
    older_keyboard(0x1B15, "Strafe (red, 3-bit)", NineRed, COMMON, false),
    older_keyboard(0x1B44, "Strafe (red)", Red, COMMON, false),
    older_keyboard(0x1B48, "Strafe RGB MK.2", Full, COMMON, true),
    // 2.2 Older protocol: mice. Their zones come from 2.2, not from byte 24 of
    // the identification (question 10); every mouse but the Glaive is sent all
    // six (4.3).
    older_mouse(0x1B12, "M65 RGB", SIX, Z_ALL),
    older_mouse(0x1B2E, "M65 PRO RGB", SIX, Z_M65_PRO),
    older_mouse(0x1B5A, "M65 RGB Elite", SIX, Z_LOGO_DPI_WHEEL),
    older_mouse(0x1B14, "Sabre RGB (optical)", SIX, Z_SABRE),
    older_mouse(0x1B19, "Sabre RGB (laser)", SIX, Z_SABRE),
    older_mouse(0x1B2F, "Sabre RGB", SIX, Z_SABRE),
    older_mouse(0x1B32, "Sabre RGB", SIX, Z_SABRE),
    older_mouse(0x1B1E, "Scimitar RGB", SIX, Z_SCIMITAR),
    older_mouse(0x1B3E, "Scimitar PRO RGB", SIX, Z_ALL),
    older_mouse(0x1B8B, "Scimitar RGB Elite", SIX, Z_ALL),
    older_mouse(0x1B3C, "Harpoon RGB", SIX, Z_ALL),
    older_mouse(0x1B75, "Harpoon RGB PRO", SIX, Z_HARPOON_PRO),
    older_mouse(0x1B34, "Glaive RGB", GLAIVE_SENT, Z_GLAIVE),
    older_mouse(0x1B74, "Glaive RGB PRO", SIX, Z_ALL),
    older_mouse(0x1B22, "Katar", SIX, Z_ALL),
    older_mouse(0x1B5D, "Ironclaw RGB", SIX, Z_LOGO_DPI_WHEEL),
    older_mouse(0x1B5C, "Nightsword RGB", SIX, Z_ALL),
    // 2.3 Older protocol: mousemat and stand.
    older_pad(0x1B3B, "MM800 RGB Polaris", Mousemat, POLARIS),
    older_pad(0x0A34, "ST100 RGB", Stand, ST100),
    // 2.4 Older protocol: wireless, battery only.
    older_wireless(0x1B35, "Dark Core RGB", Mouse),
    older_wireless(0x1B64, "Dark Core RGB (receiver)", Mouse),
    Model {
        link: Link::Either {
            older: Older::Wireless,
            older_lights: Lights::None,
        },
        ..newer(0x1B4B, "Dark Core RGB SE", Mouse, None, leds(3), true)
    },
    older_wireless(0x1B51, "Dark Core RGB SE (receiver)", Mouse),
    older_wireless(0x1B45, "K63 Wireless", Keyboard),
    older_wireless(0x1B50, "K63 Wireless (receiver)", Keyboard),
    older_wireless(0x1B8C, "K63 Wireless", Keyboard),
    older_wireless(0x1B8F, "K63 Wireless (receiver)", Keyboard),
    // 2.5 Newer protocol: keyboards. K55 CORE RGB and K55 CORE TKL RGB are left
    // out: their LED counts aren't known (question 20) and they have no battery.
    // Which keys each board has isn't given either: its shape comes from its
    // name (question 14).
    newer(0x1BA4, "K55 RGB PRO", Keyboard, None, K55_PRO, false),
    newer_keyboard(
        0x1BA1,
        "K55 RGB PRO XT",
        Some(0x01),
        Shape::Full,
        Some(137),
        false,
    ),
    // On its cable with prefix 08 and replies, as CK does (question 9).
    newer_keyboard(
        0x1B6E,
        "K57 RGB Wireless",
        None,
        Shape::Full,
        Some(137),
        true,
    ),
    newer_keyboard(0x1BA0, "K60 RGB PRO", None, Shape::Full, Some(123), false),
    newer_keyboard(
        0x1B8D,
        "K60 RGB PRO SE",
        None,
        Shape::Full,
        Some(123),
        false,
    ),
    newer_keyboard(
        0x1BAD,
        "K60 RGB PRO Low Profile",
        None,
        Shape::Full,
        Some(123),
        false,
    ),
    newer_keyboard(
        0x1B83,
        "K60 PRO (red)",
        Some(0x10),
        Shape::Full,
        None,
        false,
    ),
    newer_keyboard(0x1BC7, "K60 RGB PRO TKL", None, Shape::Tkl, None, false),
    newer_keyboard(
        0x1BED,
        "K60 RGB PRO TKL (white)",
        None,
        Shape::Tkl,
        None,
        false,
    ),
    newer_keyboard(0x1BAF, "K65 RGB MINI", None, Shape::Mini, Some(123), false),
    newer_keyboard(0x1BCF, "K65 RGB MINI", None, Shape::Mini, Some(123), false),
    newer_keyboard(0x1BC3, "K65 RGB MINI", None, Shape::Mini, Some(123), false),
    newer_keyboard(0x1BD7, "K65 PRO MINI", None, Shape::Arrows, None, false),
    newer_keyboard(0x2B10, "K65 PLUS Wireless", None, Shape::Compact, None, true),
    newer_keyboard(0x2B11, "K65 PLUS Wireless", None, Shape::Compact, None, true),
    newer_keyboard(0x2B23, "K65 PLUS Wireless", None, Shape::Compact, None, true),
    newer_keyboard(0x1B73, "K70 RGB TKL", None, Shape::Tkl, Some(193), false),
    newer_keyboard(
        0x1BB9,
        "K70 RGB TKL Champion Series",
        None,
        Shape::Tkl,
        Some(193),
        false,
    ),
    newer_keyboard(0x1BC4, "K70 RGB PRO", None, Shape::Full, None, false),
    newer_keyboard(0x1BB3, "K70 PRO", None, Shape::Full, Some(193), false),
    newer_keyboard(
        0x1BD4,
        "K70 PRO (optical)",
        None,
        Shape::Full,
        Some(193),
        false,
    ),
    newer_keyboard(
        0x1BB6,
        "K70 PRO MINI Wireless",
        None,
        Shape::Mini,
        None,
        true,
    ),
    newer_keyboard(
        0x1BD3,
        "K70 PRO MINI Wireless (white)",
        None,
        Shape::Mini,
        None,
        true,
    ),
    newer_keyboard(
        0x1BFD,
        "K70 CORE RGB",
        Some(0x22),
        Shape::Full,
        Some(123),
        false,
    ),
    newer_keyboard(
        0x1BFF,
        "K70 CORE RGB",
        Some(0x22),
        Shape::Full,
        Some(123),
        false,
    ),
    newer_keyboard(
        0x2B0A,
        "K70 CORE RGB",
        Some(0x22),
        Shape::Full,
        Some(123),
        false,
    ),
    newer_keyboard(0x2B01, "K70 CORE RGB TKL", None, Shape::Tkl, None, false),
    newer_keyboard(
        0x2B02,
        "K70 CORE TKL Wireless",
        None,
        Shape::Tkl,
        None,
        true,
    ),
    newer_keyboard(0x2B14, "K70 PRO TKL", None, Shape::Tkl, None, false),
    newer_keyboard(0x1BC0, "K70 MAX", Some(0x22), Shape::Full, Some(142), false),
    newer_keyboard(
        0x1B89,
        "K95 RGB Platinum XT",
        None,
        Shape::Full,
        Some(156),
        false,
    ),
    newer_keyboard(
        0x1B7C,
        "K100 RGB (optical)",
        None,
        Shape::Full,
        Some(193),
        false,
    ),
    newer_keyboard(
        0x1BC5,
        "K100 RGB (optical)",
        None,
        Shape::Full,
        Some(193),
        false,
    ),
    newer_keyboard(
        0x1B7D,
        "K100 RGB (mechanical)",
        None,
        Shape::Full,
        Some(193),
        false,
    ),
    newer_keyboard(0x1BAB, "K100 AIR Wireless", None, Shape::Full, None, true),
    // 2.12 Newer protocol: keyboards on their cable only.
    board(0x2B0D, "Vanguard 96", 2, Head::Long, Map::V96, 137),
    board(0x2B0E, "Vanguard Pro 96", 2, Head::Long, Map::V96, 137),
    board(
        0x2B54,
        "Vanguard Pro 96 SS/GUMA Edition",
        2,
        Head::Long,
        Map::V96,
        137,
    ),
    board(0x2B04, "MAKR 75", 1, Head::Short, Map::M75, 146),
    board(0x2B1A, "MAKR Pro 75", 1, Head::Short, Map::M75, 146),
    board(
        0x2B5B,
        "MAKR Pro 75 hololive Momosuzu Nene Edition",
        1,
        Head::Short,
        Map::M75,
        146,
    ),
    board(
        0x2B0C,
        "Galleon 100 SD",
        1,
        Head::LongWithSession,
        Map::G100,
        146,
    ),
    board(
        0x2B31,
        "Clipper Pro Mini 60",
        2,
        Head::Unsure,
        Map::C60,
        137,
    ),
    // 2.6 Newer protocol: mice and mousemats. The Sabre RGB PRO and Sabre PRO CS
    // are left out: their LED counts aren't known and they have no battery. The
    // Scimitar Elite Wireless SE, whose count isn't known either, is battery only
    // (question 20); the Harpoon V2 Wireless belongs to the second-generation
    // receiver and is left alone (2.12).
    newer(0x1B70, "M55 RGB PRO", Mouse, None, Lights::Leds(M55), false),
    newer(
        0x1B9E,
        "M65 RGB Ultra",
        Mouse,
        None,
        Lights::Leds(M65_ULTRA),
        false,
    ),
    newer(
        0x1BB5,
        "M65 RGB Ultra Wireless",
        Mouse,
        None,
        Lights::Leds(LOGO_DPI),
        true,
    ),
    newer(
        0x1BD6,
        "M65 RGB Ultra Wireless",
        Mouse,
        None,
        Lights::Leds(LOGO_DPI),
        true,
    ),
    newer(0x1BF0, "M75", Mouse, None, Lights::Leds(LOGO_WHEEL), false),
    newer(
        0x1BF1,
        "M75 Wireless",
        Mouse,
        None,
        Lights::Leds(LOGO_UNDERSIDE),
        true,
    ),
    newer(
        0x2B08,
        "M75 Wireless",
        Mouse,
        None,
        Lights::Leds(LOGO_UNDERSIDE),
        true,
    ),
    newer(0x1B93, "Katar PRO", Mouse, None, Lights::Leds(LED_1), false),
    newer(
        0x1BAC,
        "Katar PRO XT",
        Mouse,
        None,
        Lights::Leds(LED_1),
        false,
    ),
    newer(
        0x1BBA,
        "Katar PRO V2 or Katar Elite Wireless",
        Mouse,
        None,
        Lights::Leds(WHEEL_DPI),
        false,
    ),
    newer(0x1B4C, "Ironclaw RGB Wireless", Mouse, None, IRONCLAW, true),
    newer(0x2B32, "Ironclaw Wireless SE", Mouse, None, IRONCLAW, true),
    newer(
        0x1B5E,
        "Harpoon RGB Wireless",
        Mouse,
        None,
        Lights::Leds(HARPOON),
        true,
    ),
    newer(
        0x1B80,
        "Dark Core RGB PRO",
        Mouse,
        None,
        Lights::Leds(DARK_CORE_PRO),
        true,
    ),
    newer(
        0x1B7E,
        "Dark Core RGB PRO SE",
        Mouse,
        None,
        Lights::Leds(DARK_CORE_PRO),
        true,
    ),
    newer(
        0x1BE3,
        "Scimitar RGB Elite",
        Mouse,
        None,
        Lights::Leds(SCIMITAR_ELITE),
        false,
    ),
    newer(
        0x1BDB,
        "Scimitar RGB Elite Wireless",
        Mouse,
        None,
        leds(4),
        true,
    ),
    newer(
        0x2B22,
        "Scimitar Elite Wireless SE",
        Mouse,
        None,
        Lights::None,
        true,
    ),
    newer(0x1B98, "Sabre RGB PRO Wireless", Mouse, None, leds(4), true),
    newer(0x1BB8, "Nightsabre Wireless", Mouse, None, leds(15), true),
    newer(0x1BB2, "Darkstar Wireless", Mouse, None, leds(13), true),
    newer(
        0x1B9B,
        "MM700 RGB",
        Mousemat,
        Some(0x01),
        Lights::Leds(MM700),
        false,
    ),
    newer(
        0x1BC9,
        "MM700 RGB 3XL",
        Mousemat,
        Some(0x01),
        Lights::Leds(MM700),
        false,
    ),
    // 2.7 Receivers (first generation).
    receiver(0x1BA6, "Slipstream wireless receiver"),
    receiver(0x1B65, "Harpoon RGB Wireless (receiver)"),
    receiver(0x1B66, "Ironclaw RGB Wireless (receiver)"),
    receiver(0x1B7F, "Dark Core RGB PRO SE (receiver)"),
    receiver(0x1B81, "Dark Core RGB PRO (receiver)"),
    receiver(0x1BDC, "M75 Wireless (receiver)"),
    receiver(0x2B00, "Ironclaw Wireless SE (receiver)"),
    receiver(0x1B62, "K57 RGB Wireless (receiver)"),
    receiver(0x2B07, "K65 PLUS Wireless (receiver)"),
    // 2.8 Headsets with report 02. Those whose lighting is unknown are battery
    // only (question 20). Mute property, settings and cable prefix from
    // corsair-headsets.md 2.1, 4.2 and 7.4; the Virtuoso MAX isn't read for mute, as
    // no source shows its property (its question 13). The HS80 v2 MAX's is the one
    // its microphone light follows (7.9).
    headset(
        0x0A69,
        "HS80 RGB Wireless",
        3,
        false,
        Some(0x01),
        Lights::Leds(HS80),
        MUTE_A6,
    ),
    // The same headset's cable id as the kernel's audio name map gives it
    // (corsair-headsets.md 2.3).
    headset(
        0x0A6A,
        "HS80 RGB Wireless",
        3,
        false,
        Some(0x01),
        Lights::Leds(HS80),
        MUTE_A6,
    ),
    headset(
        0x0A6B,
        "HS80 RGB Wireless (receiver)",
        3,
        true,
        Some(0x01),
        Lights::Leds(HS80),
        MUTE_A6,
    ),
    headset(
        0x0A73,
        "HS80 RGB Wireless (receiver)",
        3,
        true,
        Some(0x01),
        Lights::Leds(HS80),
        MUTE_A6,
    ),
    headset(
        0x0A41,
        "Virtuoso RGB Wireless",
        3,
        false,
        Some(0x01),
        leds(3),
        PLAIN,
    ),
    headset(
        0x0A43,
        "Virtuoso RGB Wireless",
        3,
        false,
        Some(0x01),
        leds(3),
        PLAIN,
    ),
    headset(
        0x0A42,
        "Virtuoso RGB Wireless (receiver)",
        3,
        true,
        Some(0x01),
        leds(3),
        PLAIN,
    ),
    headset(
        0x0A44,
        "Virtuoso RGB Wireless (receiver)",
        3,
        true,
        Some(0x01),
        leds(3),
        PLAIN,
    ),
    headset(
        0x0A62,
        "Virtuoso RGB Wireless XT",
        3,
        false,
        None,
        Lights::None,
        XT,
    ),
    headset(
        0x0A64,
        "Virtuoso RGB Wireless XT (receiver)",
        3,
        true,
        None,
        Lights::None,
        XT,
    ),
    headset(
        0x0A3D,
        "Virtuoso RGB Wireless SE",
        3,
        false,
        None,
        Lights::None,
        SE,
    ),
    headset(
        0x0A3F,
        "Virtuoso RGB Wireless SE",
        3,
        false,
        None,
        Lights::None,
        SE,
    ),
    headset(
        0x0A3E,
        "Virtuoso RGB Wireless SE (receiver)",
        3,
        true,
        None,
        Lights::None,
        SE,
    ),
    headset(
        0x0A40,
        "Virtuoso RGB Wireless SE (receiver)",
        3,
        true,
        None,
        Lights::None,
        SE,
    ),
    headset(
        0x2A02,
        "Virtuoso MAX Wireless (receiver)",
        4,
        true,
        None,
        Lights::None,
        PLAIN,
    ),
    headset(
        0x2A03,
        "Virtuoso MAX Wireless (Xbox receiver)",
        4,
        true,
        None,
        Lights::None,
        PLAIN,
    ),
    headset(
        0x0A97,
        "HS80 MAX Wireless (receiver)",
        4,
        true,
        None,
        Lights::None,
        MUTE_A6,
    ),
    headset(
        0x2A0F,
        "HS80 MAX Wireless (receiver)",
        4,
        true,
        None,
        Lights::None,
        MUTE_A6,
    ),
    headset(
        0x2A0C,
        "HS80 MAX Wireless (Xbox receiver)",
        3,
        true,
        None,
        Lights::None,
        MUTE_A6,
    ),
    headset(
        0x2A1A,
        "HS80 v2 MAX (receiver)",
        3,
        true,
        Some(0x22),
        Lights::WithMuteLight(LOGO),
        MUTE_A6,
    ),
    headset(
        0x2A1B,
        "HS80 v2 MAX",
        3,
        false,
        Some(0x22),
        Lights::WithMuteLight(LOGO),
        MUTE_A6,
    ),
    headset(
        0x2A08,
        "Void Wireless v2 (receiver)",
        4,
        true,
        Some(0x22),
        Lights::Leds(VOID_V2),
        MUTE_A6,
    ),
    headset(
        0x2A09,
        "Void Wireless v2",
        4,
        false,
        Some(0x22),
        Lights::Leds(VOID_V2),
        MUTE_A6,
    ),
    headset(
        0x2A12,
        "Void v2 MAX (receiver)",
        3,
        true,
        Some(0x22),
        Lights::Leds(VOID_V2),
        MUTE_A6,
    ),
    headset(
        0x2A05,
        "Void v2 MAX (Xbox receiver)",
        3,
        true,
        Some(0x22),
        Lights::Leds(VOID_V2),
        MUTE_A6,
    ),
    headset(
        0x2A10,
        "Void v2 MAX",
        3,
        false,
        Some(0x22),
        Lights::Leds(VOID_V2),
        MUTE_A6,
    ),
    // 2.8 Void family. Lighting only where a source shows it working; the USB
    // and Surround models without it have nothing to drive and are left out, and
    // the receivers without it are battery only (question 20).
    void(0x0A14, "Void Wireless (receiver)", EARCUPS, true),
    void(0x0A1A, "Void Wireless (receiver)", EARCUPS, true),
    void(0x0A51, "Void Wireless (receiver)", EARCUPS, true),
    void(0x0A55, "Void Wireless (receiver)", EARCUPS, true),
    void(0x0A0C, "Void Wireless (receiver)", &[], true),
    void(0x0A2B, "Void Wireless (receiver)", &[], true),
    void(0x1B23, "Void Wireless (receiver)", &[], true),
    void(0x1B25, "Void Wireless (receiver)", &[], true),
    void(0x1B27, "Void Wireless (receiver)", &[], true),
    void(0x0A16, "Void Wireless (receiver)", &[], true),
    void(0x0A75, "Void Wireless (receiver)", &[], true),
    // corsair-headsets.md 2.1: the HS70 Wireless and HS70 PRO Wireless receivers
    // (which id is which isn't said), without lighting: battery and boom.
    void(0x0A38, "HS70 Wireless (receiver)", &[], true),
    void(0x0A4F, "HS70 Wireless (receiver)", &[], true),
    void(0x0A17, "Void USB", EARCUPS, false),
    void(0x0A1D, "Void USB", EARCUPS, false),
    void(0x0A88, "HS80 RGB USB", LOGO, false),
];

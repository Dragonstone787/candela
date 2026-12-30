//! The products of section 2 of `docs/protocols/razer.md` and of
//! `docs/protocols/razer-2.md` that speak the 90-byte report, with what the driver
//! needs to know about each: one entry per USB product id. The Kraken headsets in
//! their own formats are in [`super::kraken`].

use super::keymaps;
use super::layout::{Board, Laptop, Layout, Part, Shape, dark, part};
use super::protocol::{BACKLIGHT, REPORT_ID, REPORT_ID_SOUNDBAR, TID_1F, TID_3F, TID_9F, TID_FF};

/// Waits between a write and the first read of its reply, in microseconds
/// (section 8): the default, keyboards through their receiver, many newer and
/// wireless mice (and two docks), the Viper Ultimate and DeathAdder V2 Pro.
pub(super) const WAIT_DEFAULT: u32 = 600;
pub(super) const WAIT_KEYBOARD_RECEIVER: u32 = 4_900;
pub(super) const WAIT_MOUSE: u32 = 31_000;
pub(super) const WAIT_SLOW_MOUSE: u32 = 59_900;

/// What kind of product it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Keyboard,
    Mouse,
    Mousemat,
    /// A headset stand (Base Station).
    Stand,
    Dock,
    ChargingPad,
    /// The Chroma Addressable RGB Controller.
    Controller,
    /// The keyboard of a Blade or Book laptop (razer-2.md 2.1).
    Laptop,
    /// The Kraken Kitty Edition and the Tiamat 7.1 V2 (razer-2.md 2.3).
    Headset,
    /// Nommo speakers and Leviathan soundbars (razer-2.md 2.6).
    Speaker,
    /// The Raptor 27.
    Monitor,
    /// LED channels: the Chroma HDK and the PC Case Lighting Kit.
    Strip,
    /// The other Chroma accessories of razer-2.md 2.7.
    Accessory,
}

/// The command set (section 2's variant): extended (lighting class 0x0F, also the
/// ARGB controller's), standard (class 0x03), the standard set with the one-row
/// frame `03 0C` (razer-2.md 6.2, razer.md 16.4 to 16.7), or no frame: each LED's
/// colour by its id, `03 01` (section 16.12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Set {
    Extended,
    Standard,
    OneRow,
    PerLed,
}

impl Set {
    /// Class 0x03's frames: no saved-lighting reads, the show-frame command
    /// `03 0A 05 00`.
    pub(super) fn is_standard(self) -> bool {
        matches!(self, Set::Standard | Set::OneRow)
    }
}

/// One product id of section 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Model {
    pub(super) pid: u16,
    /// The product's name without "Razer"; a product's cable and receiver ids share it.
    pub(super) name: &'static str,
    pub(super) kind: Kind,
    pub(super) set: Set,
    /// The transaction id; where the sources disagree (†), OpenRazer's value.
    pub(super) tid: u8,
    /// The other source's transaction id (†), tried when `tid` gets no answer.
    pub(super) alt_tid: Option<u8>,
    /// A third one, tried last (the laptops' 0x1F, razer-2.md 2.1).
    pub(super) alt2_tid: Option<u8>,
    /// The transaction id of the frame messages when it differs from the other
    /// commands' (the Blade of Late 2016, razer-2.md 2.1).
    pub(super) frame_tid: Option<u8>,
    /// The report id in front of the message (razer-2.md section 3).
    pub(super) report_id: u8,
    /// A wireless receiver's id: replies to every message are read (section 7).
    pub(super) receiver: bool,
    /// The transaction id of the battery and charging reads, on devices that have
    /// them (section 2's "Battery").
    pub(super) battery_tid: Option<u8>,
    /// Microseconds between a write and the first read of its reply.
    pub(super) wait_us: u32,
    pub(super) layout: Layout,
    /// The LED id of the effect and brightness reads when the device gives no
    /// region list (section 6).
    pub(super) led_id: u8,
    /// The brightness range's top (section 8).
    pub(super) brightness_max: u8,
    /// Answers the active-profile read (section 10).
    pub(super) active_profile: bool,
    /// Takes the device-mode commands (sections 6 and 7).
    pub(super) device_mode: bool,
    /// Drops the lighting after 2.5 s without a message: gets a device-mode read
    /// as a keep-alive (razer-2.md 7.1).
    pub(super) keep_awake: bool,
    /// Its brightness goes through the standard set's `03 83` and `03 03` with this
    /// LED id (razer-2.md 6.1, 6.2), not through `0F 84` and `0F 04`.
    pub(super) standard_brightness: Option<u8>,
    /// Section 2 of razer-2.md isn't sure it takes frames, or how wide its rows
    /// are: one black frame row (never shown) is tried at open, and a refusal
    /// closes the device.
    pub(super) trial: bool,
    /// Its LEDs are white: colours are sent as equal red, green and blue (sections
    /// 16.4 and 16.6).
    pub(super) white: bool,
    /// [`Set::PerLed`]: the LED ids, in the order of its LEDs.
    pub(super) leds: &'static [u8],
    /// Also a fan controller: lighting frames only (section 16.7).
    pub(super) frames_only: bool,
}

impl Model {
    const fn new(pid: u16, name: &'static str, kind: Kind, tid: u8, layout: Layout) -> Self {
        Self {
            pid,
            name,
            kind,
            set: Set::Extended,
            tid,
            alt_tid: None,
            alt2_tid: None,
            frame_tid: None,
            report_id: REPORT_ID,
            receiver: false,
            battery_tid: None,
            wait_us: WAIT_DEFAULT,
            layout,
            led_id: match kind {
                Kind::Keyboard => 0x05,
                _ => 0x00,
            },
            brightness_max: 0xFF,
            active_profile: false,
            device_mode: false,
            keep_awake: false,
            standard_brightness: None,
            trial: false,
            white: false,
            leds: &[],
            frames_only: false,
        }
    }

    const fn white(self) -> Self {
        Self {
            white: true,
            ..self
        }
    }

    /// Transaction id 0x1F, then the 0xFF OpenRazer uses (section 16.12).
    const fn per_led(self, leds: &'static [u8]) -> Self {
        Self {
            set: Set::PerLed,
            leds,
            alt_tid: Some(TID_FF),
            ..self
        }
    }

    const fn frames_only(self) -> Self {
        Self {
            frames_only: true,
            ..self
        }
    }

    const fn alt(self, tid: u8) -> Self {
        Self {
            alt_tid: Some(tid),
            ..self
        }
    }

    const fn alt2(self, tid: u8) -> Self {
        Self {
            alt2_tid: Some(tid),
            ..self
        }
    }

    const fn frames_with(self, tid: u8) -> Self {
        Self {
            frame_tid: Some(tid),
            ..self
        }
    }

    const fn soundbar(self) -> Self {
        Self {
            report_id: REPORT_ID_SOUNDBAR,
            ..self
        }
    }

    const fn one_row(self) -> Self {
        Self {
            set: Set::OneRow,
            ..self
        }
    }

    const fn keep_awake(self) -> Self {
        Self {
            keep_awake: true,
            ..self
        }
    }

    const fn standard_brightness(self, led: u8) -> Self {
        Self {
            standard_brightness: Some(led),
            ..self
        }
    }

    const fn trial(self) -> Self {
        Self {
            trial: true,
            ..self
        }
    }

    const fn receiver(self) -> Self {
        Self {
            receiver: true,
            ..self
        }
    }

    const fn battery(self, tid: u8) -> Self {
        Self {
            battery_tid: Some(tid),
            ..self
        }
    }

    const fn wait(self, wait_us: u32) -> Self {
        Self { wait_us, ..self }
    }

    const fn led(self, led_id: u8) -> Self {
        Self { led_id, ..self }
    }

    const fn standard(self) -> Self {
        Self {
            set: Set::Standard,
            ..self
        }
    }

    const fn brightness_max(self, brightness_max: u8) -> Self {
        Self {
            brightness_max,
            ..self
        }
    }

    const fn active_profile(self) -> Self {
        Self {
            active_profile: true,
            ..self
        }
    }

    const fn device_mode(self) -> Self {
        Self {
            device_mode: true,
            ..self
        }
    }

    /// The transaction ids to try, in order (section 5).
    pub(super) fn tids(&self) -> impl Iterator<Item = u8> {
        [Some(self.tid), self.alt_tid, self.alt2_tid].into_iter().flatten()
    }

    /// Lists the devices paired with it (section 7): the receivers and the Mouse
    /// Dock Pro.
    pub(super) fn lists_paired(&self) -> bool {
        self.receiver || self.pid == MOUSE_DOCK_PRO
    }

    /// The ARGB controller, which takes its colours on a second interface.
    pub(super) fn is_argb(&self) -> bool {
        self.layout == Layout::Channels
    }

    /// The product also has a cable id and a receiver id.
    pub(super) fn has_twin(&self) -> bool {
        MODELS
            .iter()
            .any(|m| m.name == self.name && m.receiver != self.receiver)
    }
}

pub(super) const MOUSE_DOCK_PRO: u16 = 0x00A4;
pub(super) const MOUSE_DOCK_V2_PRO: u16 = 0x00F1;

const fn keyboard(pid: u16, name: &'static str, tid: u8, layout: Layout) -> Model {
    Model::new(pid, name, Kind::Keyboard, tid, layout)
}

const fn mouse(pid: u16, name: &'static str, tid: u8, parts: &'static [Part]) -> Model {
    Model::new(pid, name, Kind::Mouse, tid, row(parts))
}

const fn board(b: Board) -> Layout {
    Layout::Board(b)
}

const fn laptop(l: Laptop) -> Layout {
    Layout::Laptop(l)
}

/// One linear zone per row (razer-2.md 9.6).
const fn rows(names: &'static [&'static str], cols: u8) -> Layout {
    Layout::Rows { names, cols }
}

/// A Blade or Book laptop's keyboard (razer-2.md 2.1): the standard set,
/// OpenRazer's transaction id 0xFF first, then OpenRGB's 0x3F (†), then 0x1F; the
/// backlight's LED id 05.
const fn blade(pid: u16, name: &'static str, layout: Layout) -> Model {
    Model::new(pid, name, Kind::Laptop, TID_FF, layout)
        .standard()
        .alt(TID_3F)
        .alt2(TID_1F)
        .standard_brightness(BACKLIGHT)
}

/// A laptop only OpenRazer lists: 0xFF, then 0x1F.
const fn blade_or(pid: u16, name: &'static str, layout: Layout) -> Model {
    Model::new(pid, name, Kind::Laptop, TID_FF, layout)
        .standard()
        .alt(TID_1F)
        .standard_brightness(BACKLIGHT)
}

/// A laptop for which OpenRGB uses 0x1F (†): 0xFF, then 0x1F.
const fn blade_1f(pid: u16, name: &'static str, layout: Layout) -> Model {
    blade_or(pid, name, layout)
}

const fn plain(rows: u8, cols: u8) -> Layout {
    Layout::Plain {
        rows,
        cols,
        alt: None,
    }
}

/// A plain matrix whose size the sources dispute (†): the smaller one, so no
/// column or row is addressed that may not exist, unless the region list names the
/// other (section 14).
const fn plain_or(rows: u8, cols: u8, alt: (u8, u8)) -> Layout {
    Layout::Plain {
        rows,
        cols,
        alt: Some(alt),
    }
}

const fn row(parts: &'static [Part]) -> Layout {
    Layout::Row {
        parts,
        shape: Shape::Parts,
        alt: None,
    }
}

/// A row whose length the sources dispute (†): the shorter one unless the region
/// list names the other.
const fn row_or(parts: &'static [Part], alt: &'static [Part]) -> Layout {
    Layout::Row {
        parts,
        shape: Shape::Parts,
        alt: Some(alt),
    }
}

const fn ring(parts: &'static [Part]) -> Layout {
    Layout::Row {
        parts,
        shape: Shape::Ring,
        alt: None,
    }
}

// Rows of named LEDs, in column order (section 9.5).
const LOGO: &[Part] = &[part("Logo", 1)];
const WHEEL: &[Part] = &[part("Scroll wheel", 1)];
const WHEEL_LOGO: &[Part] = &[part("Scroll wheel", 1), part("Logo", 1)];
const LOGO_WHEEL: &[Part] = &[part("Logo", 1), part("Scroll wheel", 1)];
const BASILISK_V3: &[Part] = &[
    part("Logo", 1),
    part("Scroll wheel", 1),
    part("Underglow", 9),
];
const BASILISK_V3_PRO: &[Part] = &[
    part("Logo", 1),
    part("Scroll wheel", 1),
    part("Underglow", 11),
];
const BASILISK_ULTIMATE: &[Part] = &[
    part("Scroll wheel", 1),
    part("Logo", 1),
    part("Left strip", 8),
    part("Right strip", 4),
];
const NAGA_PRO: &[Part] = &[
    part("Scroll wheel", 1),
    part("Logo", 1),
    part("Side keypad", 1),
];
const NAGA: &[Part] = &[
    part("Logo", 1),
    part("Scroll wheel", 1),
    part("Side keypad", 1),
];
const LOGO_KEYPAD: &[Part] = &[part("Logo", 1), part("Side keypad", 1)];
const COBRA_PRO: &[Part] = &[
    part("Logo", 1),
    part("Scroll wheel", 1),
    part("Underglow", 9),
];
const MAMBA_ELITE: &[Part] = &[
    part("Scroll wheel", 1),
    part("Logo", 1),
    part("Left strip", 9),
    part("Right strip", 9),
];
// Section 16.6.
const BASILISK_V4_PRO: &[Part] = &[
    part("Logo", 1),
    part("Scroll wheel", 1),
    part("Light strip", 5),
];
const UNDERGLOW_1: &[Part] = &[part("Underglow", 1)];
const COBRA_HYPERSPEED: &[Part] = &[part("Logo", 1), part("Underglow", 3)];
const PHANTOM_GREEN: &[Part] = &[part("Scroll wheel", 1), part("Underglow", 11), dark(1)];
const PRO_CLICK_V2: &[Part] = &[part("Left side", 6), part("Back", 2), part("Right side", 6)];
// From the front down the left side, round the back and up the right side.
const PRO_CLICK_V2_VERTICAL: &[Part] = &[part("Edge", 18)];
const BASILISK_MOBILE: &[Part] = &[part("Logo", 1), part("Left side", 1)];
const LANCEHEAD: &[Part] = &[
    part("Scroll wheel", 1),
    part("Logo", 1),
    part("Left strip", 7),
    part("Right strip", 7),
];
const MAMBA_TE: &[Part] = &[
    part("Left strip", 7),
    part("Right strip", 7),
    part("Logo", 1),
    part("Scroll wheel", 1),
];
const WHEEL_KEYPAD: &[Part] = &[part("Scroll wheel", 1), part("Side keypad", 1)];
// Rows whose order or names aren't described: the LEDs as one line.
const LEDS_2: &[Part] = &[part("LEDs", 2)];
const LEDS_15: &[Part] = &[part("LEDs", 15)];
// The Ornata V3's zones under the keys, left to right (a guess, section 9.4).
const ORNATA_V3: &[Part] = &[part("Keys", 10)];
const ORNATA_V3_TKL: &[Part] = &[part("Keys", 8)];
const ORNATA_V3_X: &[Part] = &[part("Keys", 1)];
// Mousemats: along the edge; the order isn't described (section 9.5).
const EDGE_19: &[Part] = &[part("Edge", 19)];
const EDGE_17: &[Part] = &[part("Edge", 17)];
const MAT: &[Part] = &[part("Mousemat", 1)];
// Sections 16.6 and 16.7. The HyperFlux pair is one device of 1 × 17, 14 lit.
const FIREFLY_2016: &[Part] = &[
    part("Right edge", 5),
    part("Front edge", 6),
    part("Left edge", 4),
];
const HYPERFLUX: &[Part] = &[
    part("Scroll wheel", 1),
    part("Logo", 1),
    part("Edge", 12),
    dark(3),
];
const RING_8: &[Part] = &[part("Ring", 8)];
const RING_10: &[Part] = &[part("Ring", 10)];
const DOCK: &[Part] = &[part("Dock", 1)];
const DOCK_PRO: &[Part] = &[part("Lights", 8)];
const DOCK_PRO_9: &[Part] = &[part("Lights", 9)];
const BASE_STATION: &[Part] = &[part("Light", 15)];
// Laptops that light one LED or one row (razer-2.md 9.5).
const WHOLE_KEYBOARD: &[Part] = &[part("Keyboard", 1)];
const KEYBOARD_ROW: &[Part] = &[part("Keyboard", 16)];
const KEYBOARD_12: &[Part] = &[part("Keyboard", 12)];
const WHOLE_KEYPAD: &[Part] = &[part("Keypad", 1)];
// Headsets, speakers and accessories (razer-2.md 2.3 to 2.7 and 9.6). Where no
// source names the LEDs, they are one line in column order.
const LEDS_4: &[Part] = &[part("LEDs", 4)];
const TIAMAT: &[Part] = &[
    part("Controller", 15),
    part("Left cup", 1),
    part("Right cup", 1),
];
const UNDERGLOW_14: &[Part] = &[part("Underglow", 14)];
const CORE: &[Part] = &[part("Side window", 1), part("Strip", 8)];
const CORE_X: &[Part] = &[part("Side window", 1), part("Strip", 15)];
const LIGHTS_8: &[Part] = &[part("Lights", 8)];
const LIGHTS_12: &[Part] = &[part("Lights", 12)];
const LIGHTS_15: &[Part] = &[part("Lights", 15)];
// Down the left side, along the front to the right, up the right side.
const THUNDERBOLT_5: &[Part] = &[
    part("Left side", 5),
    part("Front", 9),
    part("Right side", 4),
];
const LIGHTS_18: &[Part] = &[part("Lights", 18)];
const LIGHTS_20: &[Part] = &[part("Lights", 20)];
const NOMMO_CHROMA: &[&str] = &["Right speaker", "Left speaker"];
const NOMMO_PRO: &[&str] = &["Left speaker", "Right speaker"];
const NOMMO_V2: &[Part] = &[part("Right speaker", 6), part("Left speaker", 6)];
const LEVIATHAN_V2: &[&str] = &["Underglow, row 1", "Underglow, row 2"];
const TOMAHAWK: &[&str] = &["Side 1", "Side 2"];
const CHANNELS_2: &[&str] = &["Channel 1", "Channel 2"];
const CHANNELS_4: &[&str] = &["Channel 1", "Channel 2", "Channel 3", "Channel 4"];

/// Every product id of section 2. Transaction ids marked † there carry the other
/// source's value as `alt`.
pub(super) static MODELS: &[Model] = &[
    // Keyboards. On the BlackWidow V3 family OpenRazer sends the rows with 1F and the
    // show-frame command with 3F, OpenRGB 3F for both: 3F, which both send, is tried
    // first, and one id goes with every message (section 14).
    keyboard(0x024E, "BlackWidow V3", TID_3F, board(Board::BlackWidowV3)).alt(TID_1F),
    keyboard(
        0x025A,
        "BlackWidow V3 Pro",
        TID_3F,
        board(Board::BlackWidowV3Pro),
    )
    .alt(TID_1F)
    .battery(TID_3F),
    keyboard(
        0x025C,
        "BlackWidow V3 Pro",
        TID_9F,
        board(Board::BlackWidowV3Pro),
    )
    .alt(TID_3F)
    .receiver()
    .battery(TID_9F)
    .wait(WAIT_KEYBOARD_RECEIVER),
    keyboard(
        0x0A24,
        "BlackWidow V3 Tenkeyless",
        TID_3F,
        board(Board::Tenkeyless),
    )
    .alt(TID_1F),
    keyboard(
        0x0258,
        "BlackWidow V3 Mini HyperSpeed",
        TID_1F,
        plain(5, 16),
    )
    .battery(TID_1F),
    keyboard(
        0x0271,
        "BlackWidow V3 Mini HyperSpeed",
        TID_9F,
        plain(5, 16),
    )
    .receiver()
    .battery(TID_9F)
    .wait(WAIT_KEYBOARD_RECEIVER),
    keyboard(0x0287, "BlackWidow V4", TID_1F, board(Board::BlackWidowV4)),
    keyboard(
        0x028D,
        "BlackWidow V4 Pro",
        TID_1F,
        board(Board::BlackWidowV4Pro),
    ),
    keyboard(
        0x0293,
        "BlackWidow V4 X",
        TID_1F,
        board(Board::BlackWidowV4X),
    ),
    keyboard(
        0x02A5,
        "BlackWidow V4 75%",
        TID_1F,
        Layout::Keys(&keymaps::BLACKWIDOW_V4_75),
    ),
    // Section 16.8 gives some of its keys, not the letters: no key names yet.
    keyboard(0x02B3, "BlackWidow V4 Pro 75%", TID_1F, plain(6, 18)),
    keyboard(0x02B4, "BlackWidow V4 Pro 75%", TID_1F, plain(6, 18)).receiver(),
    keyboard(
        0x02D7,
        "BlackWidow V4 Tenkeyless HyperSpeed",
        TID_1F,
        board(Board::BlackWidowV4Tkl),
    )
    .battery(TID_1F),
    keyboard(
        0x02D5,
        "BlackWidow V4 Tenkeyless HyperSpeed",
        TID_9F,
        board(Board::BlackWidowV4Tkl),
    )
    .receiver()
    .battery(TID_9F)
    .wait(WAIT_KEYBOARD_RECEIVER),
    keyboard(
        0x02D4,
        "BlackWidow V4 Low Profile Tenkeyless HyperSpeed",
        TID_1F,
        board(Board::BlackWidowV4Tkl),
    )
    .battery(TID_1F),
    keyboard(
        0x02D2,
        "BlackWidow V4 Low Profile Tenkeyless HyperSpeed",
        TID_9F,
        board(Board::BlackWidowV4Tkl),
    )
    .receiver()
    .battery(TID_9F)
    .wait(WAIT_KEYBOARD_RECEIVER),
    keyboard(
        0x02B9,
        "BlackWidow V4 Mini HyperSpeed",
        TID_1F,
        Layout::Keys(&keymaps::BLACKWIDOW_V4_MINI),
    )
    .battery(TID_1F),
    keyboard(
        0x02BA,
        "BlackWidow V4 Mini HyperSpeed",
        TID_9F,
        Layout::Keys(&keymaps::BLACKWIDOW_V4_MINI),
    )
    .receiver()
    .battery(TID_9F)
    .wait(WAIT_KEYBOARD_RECEIVER),
    keyboard(
        0x0228,
        "BlackWidow Elite",
        TID_1F,
        board(Board::BlackWidowElite),
    ),
    keyboard(
        0x0221,
        "BlackWidow Chroma V2",
        TID_3F,
        board(Board::BlackWidowChromaV2),
    )
    .standard(),
    keyboard(0x026C, "Huntsman V2", TID_1F, board(Board::HuntsmanV2)).alt(TID_3F),
    keyboard(
        0x026B,
        "Huntsman V2 Tenkeyless",
        TID_1F,
        board(Board::HuntsmanV2Tkl),
    )
    .alt(TID_3F),
    keyboard(
        0x0266,
        "Huntsman V2 Analog",
        TID_1F,
        board(Board::HuntsmanV2Analog),
    )
    .alt(TID_3F),
    keyboard(0x0257, "Huntsman Mini", TID_3F, board(Board::HuntsmanMini)),
    keyboard(
        0x0282,
        "Huntsman Mini Analog",
        TID_1F,
        board(Board::HuntsmanMini),
    ),
    keyboard(
        0x02A6,
        "Huntsman V3 Pro",
        TID_1F,
        board(Board::HuntsmanV3Pro),
    )
    .alt(TID_3F),
    keyboard(
        0x02A7,
        "Huntsman V3 Pro Tenkeyless",
        TID_1F,
        board(Board::HuntsmanV3ProTkl),
    )
    .alt(TID_3F)
    .active_profile(),
    keyboard(0x02B0, "Huntsman V3 Pro Mini", TID_1F, plain(5, 15)),
    // 6 × 22 is itself a guess (as the Huntsman V3 Pro), so no key names.
    keyboard(0x02CF, "Huntsman V3 Pro 8KHz", TID_1F, plain(6, 22)).active_profile(),
    keyboard(
        0x02EA,
        "Huntsman V3 HE Magnetic TKL 8KHz",
        TID_1F,
        board(Board::HuntsmanV3HeTkl),
    )
    .active_profile(),
    keyboard(
        0x0226,
        "Huntsman Elite",
        TID_3F,
        board(Board::HuntsmanElite),
    ),
    keyboard(
        0x0243,
        "Huntsman Tournament Edition",
        TID_3F,
        board(Board::HuntsmanTe),
    ),
    keyboard(0x02A1, "Ornata V3", TID_1F, row(ORNATA_V3)),
    keyboard(0x028F, "Ornata V3", TID_1F, row(ORNATA_V3)),
    keyboard(0x02A3, "Ornata V3 Tenkeyless", TID_1F, row(ORNATA_V3_TKL)),
    keyboard(0x0294, "Ornata V3 X", TID_1F, row(ORNATA_V3_X)),
    keyboard(0x02A2, "Ornata V3 X", TID_1F, row(ORNATA_V3_X)),
    keyboard(0x025D, "Ornata V2", TID_1F, board(Board::OrnataV2)),
    keyboard(
        0x0295,
        "DeathStalker V2",
        TID_3F,
        board(Board::DeathStalkerV2),
    )
    .alt(TID_1F),
    keyboard(
        0x0292,
        "DeathStalker V2 Pro",
        TID_3F,
        board(Board::DeathStalkerV2),
    )
    .alt(TID_9F)
    .battery(TID_1F)
    .led(0x00),
    keyboard(
        0x0290,
        "DeathStalker V2 Pro",
        TID_9F,
        board(Board::DeathStalkerV2),
    )
    .receiver()
    .battery(TID_9F)
    .wait(WAIT_KEYBOARD_RECEIVER)
    .led(0x00),
    keyboard(
        0x0298,
        "DeathStalker V2 Pro Tenkeyless",
        TID_3F,
        board(Board::DeathStalkerV2ProTkl),
    )
    .alt(TID_1F)
    .battery(TID_1F)
    .led(0x00),
    keyboard(
        0x0296,
        "DeathStalker V2 Pro Tenkeyless",
        TID_9F,
        board(Board::DeathStalkerV2ProTkl),
    )
    .receiver()
    .battery(TID_9F)
    .wait(WAIT_KEYBOARD_RECEIVER)
    .led(0x00),
    keyboard(0x025E, "Cynosa V2", TID_1F, board(Board::CynosaV2)),
    keyboard(0x022A, "Cynosa Chroma", TID_3F, board(Board::CynosaChroma)),
    // The maker's program gives it one zone (section 16.8), OpenRazer 6 × 16.
    keyboard(0x02CD, "Joro", TID_1F, plain(6, 16)).battery(TID_1F),
    // Section 16.2.
    keyboard(
        0x02D0,
        "Huntsman V3 Pro Tenkeyless 8KHz",
        TID_1F,
        board(Board::HuntsmanV3ProTkl),
    ),
    keyboard(
        0x02D8,
        "Huntsman Signature Edition",
        TID_1F,
        board(Board::HuntsmanV3ProTkl),
    ),
    keyboard(
        0x02D1,
        "Huntsman V3 Pro Mini 8KHz",
        TID_1F,
        Layout::Keys(&keymaps::HUNTSMAN_V3_PRO_MINI_8K),
    ),
    keyboard(
        0x02E4,
        "Huntsman V3 HE Magnetic Mini 65% 8KHz",
        TID_1F,
        Layout::Keys(&keymaps::HUNTSMAN_V3_HE_MINI),
    ),
    keyboard(
        0x02E6,
        "Huntsman V3 Pro Low-Profile Tenkeyless 8KHz",
        TID_1F,
        Layout::Keys(&keymaps::HUNTSMAN_V3_PRO_LP_TKL),
    ),
    keyboard(
        0x02E5,
        "Huntsman V3 Tenkeyless 8KHz",
        TID_1F,
        Layout::Keys(&keymaps::HUNTSMAN_V3_TKL),
    ),
    keyboard(
        0x02B1,
        "Huntsman V3 X Tenkeyless",
        TID_1F,
        Layout::Keys(&keymaps::HUNTSMAN_V3_X_TKL),
    ),
    keyboard(
        0x02CC,
        "BlackWidow V4 Low-Profile HyperSpeed",
        TID_1F,
        Layout::Keys(&keymaps::BLACKWIDOW_V4_LP),
    ),
    keyboard(
        0x02C9,
        "BlackWidow V4 Low-Profile HyperSpeed",
        TID_9F,
        Layout::Keys(&keymaps::BLACKWIDOW_V4_LP),
    )
    .receiver()
    .wait(WAIT_KEYBOARD_RECEIVER),
    keyboard(
        0x02F0,
        "BlackWidow V4 75% XBOX 25 Anniversary Edition",
        TID_1F,
        Layout::Keys(&keymaps::BLACKWIDOW_V4_75),
    ),
    keyboard(
        0x02E3,
        "Reclusa X Mini 65%",
        TID_1F,
        Layout::Keys(&keymaps::RECLUSA_X_MINI),
    ),
    keyboard(
        0x02EB,
        "Tartarus V2 Pro",
        TID_1F,
        Layout::Keys(&keymaps::TARTARUS_V2_PRO),
    ),
    keyboard(
        0x022B,
        "Tartarus V2",
        TID_1F,
        Layout::Keys(&keymaps::TARTARUS_V2),
    ),
    keyboard(
        0x0269,
        "Huntsman Mini (Japanese)",
        TID_1F,
        Layout::Keys(&keymaps::HUNTSMAN_MINI_JAPANESE),
    ),
    keyboard(
        0x0A23,
        "Turret for Xbox One, Gears of War 5 (keyboard)",
        TID_1F,
        board(Board::Tenkeyless),
    ),
    // Older keyboards and keypads (sections 16.4 and 16.12).
    keyboard(0x0227, "Huntsman", TID_3F, board(Board::Huntsman)),
    keyboard(0x021E, "Ornata Chroma", TID_3F, board(Board::OrnataChroma)),
    keyboard(
        0x0241,
        "BlackWidow (2019)",
        TID_1F,
        board(Board::BlackWidow2019),
    ),
    keyboard(
        0x0203,
        "BlackWidow Chroma",
        TID_3F,
        board(Board::BlackWidowChroma),
    )
    .standard(),
    keyboard(
        0x0209,
        "BlackWidow Tournament Edition Chroma",
        TID_3F,
        board(Board::BlackWidowTeChroma),
    )
    .standard(),
    keyboard(
        0x0211,
        "BlackWidow Chroma Overwatch",
        TID_3F,
        board(Board::BlackWidowOverwatch),
    )
    .standard(),
    keyboard(
        0x0216,
        "BlackWidow X Chroma",
        TID_3F,
        board(Board::BlackWidowXChroma),
    )
    .standard(),
    keyboard(
        0x021A,
        "BlackWidow X Chroma Tournament Edition",
        TID_3F,
        board(Board::BlackWidowXTe),
    )
    .standard(),
    keyboard(
        0x022C,
        "Cynosa Chroma Pro",
        TID_3F,
        board(Board::CynosaChromaPro),
    ),
    keyboard(0x023F, "Cynosa Lite", TID_3F, row(WHOLE_KEYBOARD)),
    keyboard(0x0237, "BlackWidow Essential", TID_3F, row(WHOLE_KEYBOARD)),
    keyboard(0x0277, "Pro Type Ultra", TID_1F, row(WHOLE_KEYBOARD)).white(),
    keyboard(0x027B, "Pro Type Ultra", TID_9F, row(WHOLE_KEYBOARD))
        .receiver()
        .wait(WAIT_KEYBOARD_RECEIVER)
        .white(),
    keyboard(0x0204, "DeathStalker Chroma", TID_3F, row(KEYBOARD_12)).one_row(),
    keyboard(
        0x0207,
        "Orbweaver Chroma",
        TID_3F,
        Layout::Keys(&keymaps::ORBWEAVER),
    )
    .standard(),
    keyboard(0x0208, "Tartarus Chroma", TID_1F, row(WHOLE_KEYPAD)).per_led(&[0x05]),
    // Mice.
    Model::new(
        0x0084,
        "DeathAdder V2",
        Kind::Mouse,
        TID_3F,
        row_or(LOGO, WHEEL_LOGO),
    )
    .alt(TID_1F),
    mouse(0x007C, "DeathAdder V2 Pro", TID_3F, LOGO)
        .battery(TID_3F)
        .wait(WAIT_SLOW_MOUSE)
        .led(0x05),
    mouse(0x007D, "DeathAdder V2 Pro", TID_3F, LOGO)
        .receiver()
        .battery(TID_3F)
        .wait(WAIT_SLOW_MOUSE)
        .led(0x05),
    mouse(0x008C, "DeathAdder V2 Mini", TID_3F, LOGO).alt(TID_1F),
    mouse(0x0098, "DeathAdder Essential V2", TID_1F, LOGO_WHEEL).brightness_max(100),
    mouse(0x0099, "Basilisk V3", TID_1F, BASILISK_V3),
    mouse(0x00AA, "Basilisk V3 Pro", TID_1F, BASILISK_V3_PRO)
        .battery(TID_1F)
        .wait(WAIT_MOUSE),
    mouse(0x00AB, "Basilisk V3 Pro", TID_1F, BASILISK_V3_PRO)
        .receiver()
        .battery(TID_1F)
        .wait(WAIT_MOUSE),
    mouse(0x00CC, "Basilisk V3 Pro 35K", TID_1F, BASILISK_V3_PRO)
        .battery(TID_1F)
        .wait(WAIT_MOUSE),
    mouse(0x00CD, "Basilisk V3 Pro 35K", TID_1F, BASILISK_V3_PRO)
        .receiver()
        .battery(TID_1F)
        .wait(WAIT_MOUSE),
    // OpenRazer lists a battery for this cabled mouse; section 10 says not to poll it.
    mouse(0x00CB, "Basilisk V3 35K", TID_1F, BASILISK_V3),
    mouse(0x00B9, "Basilisk V3 X HyperSpeed", TID_1F, WHEEL)
        .battery(TID_1F)
        .wait(WAIT_MOUSE),
    mouse(0x0085, "Basilisk V2", TID_1F, WHEEL_LOGO)
        .alt(TID_3F)
        .led(0x05),
    mouse(0x0086, "Basilisk Ultimate", TID_1F, BASILISK_ULTIMATE)
        .battery(TID_1F)
        .wait(WAIT_MOUSE),
    mouse(0x0088, "Basilisk Ultimate", TID_1F, BASILISK_ULTIMATE)
        .receiver()
        .battery(TID_1F)
        .wait(WAIT_MOUSE),
    mouse(0x0078, "Viper", TID_3F, LOGO).led(0x04),
    mouse(0x008A, "Viper Mini", TID_3F, LOGO).led(0x04),
    mouse(0x007A, "Viper Ultimate", TID_3F, LOGO)
        .battery(TID_FF)
        .wait(WAIT_SLOW_MOUSE)
        .led(0x05),
    mouse(0x007B, "Viper Ultimate", TID_3F, LOGO)
        .receiver()
        .battery(TID_FF)
        .wait(WAIT_SLOW_MOUSE)
        .led(0x05),
    mouse(0x008F, "Naga Pro", TID_1F, NAGA_PRO)
        .battery(TID_1F)
        .led(0x05),
    mouse(0x0090, "Naga Pro", TID_1F, NAGA_PRO)
        .receiver()
        .battery(TID_1F)
        .wait(WAIT_MOUSE)
        .led(0x05),
    mouse(0x00A7, "Naga V2 Pro", TID_1F, LOGO_KEYPAD)
        .battery(TID_1F)
        .wait(WAIT_MOUSE),
    mouse(0x00A8, "Naga V2 Pro", TID_1F, LOGO_KEYPAD)
        .receiver()
        .battery(TID_1F)
        .wait(WAIT_MOUSE),
    mouse(0x008D, "Naga Left-Handed Edition", TID_1F, NAGA),
    mouse(0x0096, "Naga X", TID_1F, LEDS_2),
    mouse(0x00E7, "Naga V3 Pro", TID_1F, NAGA),
    mouse(0x00E8, "Naga V3 Pro", TID_1F, NAGA).receiver(),
    mouse(0x00A3, "Cobra", TID_1F, LOGO).led(0x05),
    mouse(0x00AF, "Cobra Pro", TID_1F, COBRA_PRO)
        .battery(TID_1F)
        .wait(WAIT_MOUSE),
    mouse(0x00B0, "Cobra Pro", TID_1F, COBRA_PRO)
        .receiver()
        .battery(TID_1F)
        .wait(WAIT_MOUSE),
    mouse(0x006C, "Mamba Elite", TID_1F, MAMBA_ELITE),
    // Section 16.6.
    mouse(0x00E2, "Basilisk V4 Pro", TID_1F, BASILISK_V4_PRO).wait(WAIT_MOUSE),
    mouse(0x00E3, "Basilisk V4 Pro", TID_1F, BASILISK_V4_PRO)
        .receiver()
        .wait(WAIT_MOUSE),
    mouse(0x00EB, "Basilisk V4 HyperSpeed", TID_1F, UNDERGLOW_1).wait(WAIT_MOUSE),
    mouse(0x00EA, "Basilisk V4 HyperSpeed", TID_1F, UNDERGLOW_1)
        .receiver()
        .wait(WAIT_MOUSE),
    mouse(0x00DA, "Cobra HyperSpeed", TID_1F, COBRA_HYPERSPEED).wait(WAIT_MOUSE),
    mouse(0x00DB, "Cobra HyperSpeed", TID_1F, COBRA_HYPERSPEED)
        .receiver()
        .wait(WAIT_MOUSE),
    mouse(0x00D6, "Basilisk V3 Pro 35K Phantom Green", TID_1F, PHANTOM_GREEN).wait(WAIT_MOUSE),
    mouse(0x00D7, "Basilisk V3 Pro 35K Phantom Green", TID_1F, PHANTOM_GREEN)
        .receiver()
        .wait(WAIT_MOUSE),
    mouse(0x00D0, "Pro Click V2", TID_1F, PRO_CLICK_V2).wait(WAIT_MOUSE),
    mouse(0x00D1, "Pro Click V2", TID_1F, PRO_CLICK_V2)
        .receiver()
        .wait(WAIT_MOUSE),
    mouse(0x00C7, "Pro Click V2 Vertical", TID_1F, PRO_CLICK_V2_VERTICAL).wait(WAIT_MOUSE),
    mouse(0x00C8, "Pro Click V2 Vertical", TID_1F, PRO_CLICK_V2_VERTICAL)
        .receiver()
        .wait(WAIT_MOUSE),
    mouse(0x00D3, "Basilisk Mobile", TID_1F, BASILISK_MOBILE).wait(WAIT_MOUSE),
    mouse(0x00D4, "Basilisk Mobile", TID_1F, BASILISK_MOBILE)
        .receiver()
        .wait(WAIT_MOUSE),
    mouse(0x00A1, "DeathAdder V2 Lite", TID_1F, LOGO),
    mouse(0x0059, "Lancehead", TID_3F, LANCEHEAD).wait(WAIT_MOUSE),
    mouse(0x005A, "Lancehead", TID_3F, LANCEHEAD)
        .receiver()
        .wait(WAIT_MOUSE),
    mouse(0x0060, "Lancehead Tournament Edition", TID_3F, LANCEHEAD),
    mouse(0x0070, "Lancehead Wireless (2019)", TID_3F, LANCEHEAD).wait(WAIT_MOUSE),
    mouse(0x006F, "Lancehead Wireless (2019)", TID_3F, LANCEHEAD)
        .receiver()
        .wait(WAIT_MOUSE),
    mouse(0x0073, "Mamba Wireless (2018)", TID_3F, WHEEL_LOGO).wait(WAIT_MOUSE),
    mouse(0x0072, "Mamba Wireless (2018)", TID_3F, WHEEL_LOGO)
        .receiver()
        .wait(WAIT_MOUSE),
    mouse(0x005C, "DeathAdder Elite", TID_3F, LOGO_WHEEL),
    mouse(0x006E, "DeathAdder Essential", TID_3F, LOGO_WHEEL),
    // The maker's program leaves its wheel out; a column without an LED does no harm.
    mouse(0x0071, "DeathAdder Essential White Edition", TID_3F, LOGO_WHEEL).white(),
    mouse(0x0064, "Basilisk", TID_3F, WHEEL_LOGO),
    mouse(0x0065, "Basilisk Essential", TID_3F, LOGO),
    mouse(0x006A, "Abyssus Elite D.Va Edition", TID_3F, LOGO),
    mouse(0x006B, "Abyssus Essential", TID_3F, LOGO),
    mouse(0x0091, "Viper 8KHz", TID_1F, LOGO),
    mouse(0x0093, "Naga Classic (2020)", TID_1F, NAGA),
    mouse(0x0067, "Naga Trinity", TID_3F, NAGA_PRO),
    mouse(0x0050, "Naga Hex V2", TID_3F, NAGA_PRO).standard(),
    mouse(
        0x0A22,
        "Turret for Xbox One, Gears of War 5 (mouse)",
        TID_1F,
        WHEEL_LOGO,
    ),
    mouse(0x0046, "Mamba Tournament Edition", TID_3F, MAMBA_TE).one_row(),
    mouse(0x0053, "Naga Chroma", TID_3F, NAGA_PRO).one_row(),
    mouse(0x0044, "Mamba (2015)", TID_3F, LEDS_15)
        .one_row()
        .wait(WAIT_MOUSE),
    mouse(0x0045, "Mamba (2015)", TID_3F, LEDS_15)
        .one_row()
        .receiver()
        .wait(WAIT_MOUSE),
    // Section 16.12: no frame, each LED by its id.
    mouse(0x0043, "DeathAdder Chroma", TID_1F, WHEEL_LOGO).per_led(&[0x01, 0x04]),
    mouse(0x003E, "Naga Epic Chroma", TID_1F, WHEEL_KEYPAD).per_led(&[0x01, 0x05]),
    // Mousemats, stands, docks and controllers.
    Model::new(0x0C04, "Firefly V2", Kind::Mousemat, TID_3F, row(EDGE_19)),
    Model::new(
        0x0C08,
        "Firefly V2 Pro",
        Kind::Mousemat,
        TID_3F,
        row(EDGE_17),
    )
    .alt(TID_1F),
    Model::new(0x0C01, "Goliathus Chroma", Kind::Mousemat, TID_3F, row(MAT)),
    Model::new(
        0x0C02,
        "Goliathus Chroma Extended",
        Kind::Mousemat,
        TID_3F,
        row(MAT),
    ),
    Model::new(
        0x0C06,
        "Goliathus Chroma 3XL",
        Kind::Mousemat,
        TID_3F,
        row(MAT),
    )
    .alt(TID_1F),
    Model::new(
        0x0C05,
        "Strider Chroma",
        Kind::Mousemat,
        TID_3F,
        row(EDGE_19),
    ),
    Model::new(
        0x0C00,
        "Firefly (2016)",
        Kind::Mousemat,
        TID_3F,
        row(FIREFLY_2016),
    )
    .one_row(),
    Model::new(
        0x0068,
        "Firefly HyperFlux",
        Kind::Mousemat,
        TID_3F,
        row(HYPERFLUX),
    ),
    Model::new(
        0x0F20,
        "Base Station V2 Chroma",
        Kind::Stand,
        TID_1F,
        ring(RING_8),
    ),
    Model::new(
        0x0F08,
        "Base Station Chroma",
        Kind::Stand,
        TID_3F,
        Layout::Row {
            parts: BASE_STATION,
            shape: Shape::BaseStation,
            alt: None,
        },
    ),
    Model::new(0x007E, "Mouse Dock Chroma", Kind::Dock, TID_3F, row(DOCK))
        .wait(WAIT_MOUSE)
        .led(0x05),
    // Polychromatic's order round the dock is irregular; shown as a line.
    Model::new(
        MOUSE_DOCK_PRO,
        "Mouse Dock Pro",
        Kind::Dock,
        TID_FF,
        row_or(DOCK_PRO, DOCK_PRO_9),
    )
    .device_mode(),
    // A ring whose order isn't described: drawn as a ring all the same.
    Model::new(
        MOUSE_DOCK_V2_PRO,
        "Mouse Dock V2 Pro",
        Kind::Dock,
        TID_FF,
        ring(RING_8),
    )
    .wait(WAIT_MOUSE),
    Model::new(
        0x0F26,
        "Charging Pad Chroma",
        Kind::ChargingPad,
        TID_1F,
        ring(RING_10),
    )
    .device_mode(),
    Model::new(
        0x0F1F,
        "Chroma Addressable RGB Controller",
        Kind::Controller,
        TID_3F,
        Layout::Channels,
    )
    .led(0x05),
    // Blade and Book laptops (razer-2.md 2.1). "Trial": OpenRazer gives no frames,
    // or the sources disagree on the row's width.
    blade(0x0205, "Blade Stealth (2016)", plain_or(6, 22, (6, 16))).trial(),
    blade(0x020F, "Blade QHD (2016)", laptop(Laptop::Blade)),
    blade(0x0210, "Blade Pro (Late 2016)", plain_or(6, 22, (6, 25))).trial(),
    blade(0x0220, "Blade Stealth (Late 2016)", laptop(Laptop::Blade)),
    // OpenRazer sends its frames with 0x3F and the rest with 0xFF; OpenRGB 0x3F
    // for everything.
    blade(0x0224, "Blade (Late 2016)", laptop(Laptop::Blade)).frames_with(TID_3F),
    blade(0x0225, "Blade Pro (2017)", laptop(Laptop::BladePro2017)),
    blade(0x022D, "Blade Stealth (Mid 2017)", laptop(Laptop::Blade)),
    blade(
        0x022F,
        "Blade Pro FullHD (2017)",
        laptop(Laptop::BladePro2017),
    ),
    blade(0x0232, "Blade Stealth (Late 2017)", laptop(Laptop::Blade)),
    blade(0x0233, "Blade 15 (2018)", laptop(Laptop::Blade15Of2018)),
    blade(0x0234, "Blade Pro (2019)", laptop(Laptop::BladePro2019)),
    blade(0x0239, "Blade Stealth (2019)", laptop(Laptop::Blade)).trial(),
    blade(0x023A, "Blade 15 (2019) Advanced", laptop(Laptop::Blade)),
    blade(0x023B, "Blade 15 (2018) Base", laptop(Laptop::Blade)).trial(),
    blade(0x0240, "Blade 15 (2018) Mercury", laptop(Laptop::Blade)),
    blade(0x0245, "Blade 15 (Mid 2019) Mercury", laptop(Laptop::Blade)),
    blade(0x0246, "Blade 15 (2019) Base", row(WHOLE_KEYBOARD)).trial(),
    blade(0x024A, "Blade Stealth (Late 2019)", row(WHOLE_KEYBOARD)).trial(),
    blade_or(0x024B, "Blade Advanced (Late 2019)", laptop(Laptop::Blade)),
    blade(0x024C, "Blade Pro (Late 2019)", laptop(Laptop::Blade)),
    blade(
        0x024D,
        "Blade 15 Studio Edition (2019)",
        laptop(Laptop::Blade),
    ),
    blade(0x0252, "Blade Stealth (Early 2020)", row(WHOLE_KEYBOARD)).trial(),
    blade(0x0253, "Blade 15 Advanced (2020)", laptop(Laptop::Blade)),
    blade(0x0255, "Blade 15 Base (Early 2020)", row(KEYBOARD_ROW)).trial(),
    blade(0x0256, "Blade Pro 17 (Early 2020)", laptop(Laptop::Blade)),
    blade(0x0259, "Blade Stealth (Late 2020)", row(KEYBOARD_ROW)).trial(),
    blade(0x0268, "Blade 15 Base (Late 2020)", laptop(Laptop::Blade)).trial(),
    blade(0x026A, "Book 13 (2020)", laptop(Laptop::Blade14)).trial(),
    blade(
        0x026D,
        "Blade 15 Advanced (Early 2021)",
        laptop(Laptop::Blade),
    ),
    blade_or(0x026E, "Blade 17 Pro (Early 2021)", laptop(Laptop::Blade)),
    blade(0x026F, "Blade 15 Base (Early 2021)", row(KEYBOARD_ROW)).trial(),
    blade(0x0270, "Blade 14 (2021)", laptop(Laptop::Blade14)).keep_awake(),
    blade(
        0x0276,
        "Blade 15 Advanced (Mid 2021)",
        laptop(Laptop::Blade15Advanced2021),
    ),
    blade(
        0x0279,
        "Blade 17 Pro (Mid 2021)",
        laptop(Laptop::Blade17Pro2021),
    ),
    blade_1f(0x027A, "Blade 15 Base (2022)", row(KEYBOARD_ROW)).trial(),
    // OpenRGB's LED id for the backlight on these three is 00 (razer-2.md 6.1).
    blade_1f(
        0x028A,
        "Blade 15 Advanced (Early 2022)",
        laptop(Laptop::Blade15Advanced2022),
    )
    .standard_brightness(0x00),
    blade_or(0x028B, "Blade 17 (2022)", laptop(Laptop::Blade)),
    blade_1f(0x028C, "Blade 14 (2022)", laptop(Laptop::Blade14Space))
        .standard_brightness(0x00)
        .keep_awake(),
    blade_1f(0x029D, "Blade 14 (2023)", laptop(Laptop::Blade14Space)).standard_brightness(0x00),
    blade_or(0x029E, "Blade 15 (2023)", laptop(Laptop::Blade)),
    blade_or(0x029F, "Blade 16 (2023)", laptop(Laptop::Blade16)),
    // Section 16.5 of razer.md, by analogy with the other Blades: it has to take a
    // frame row before it is lit.
    blade_or(
        0x02B7,
        "Blade 16 (second id)",
        laptop(Laptop::Blade16Second),
    )
    .trial(),
    blade_or(0x02A0, "Blade 18 (2023)", laptop(Laptop::Blade)),
    blade_or(0x02B6, "Blade 14 (2024)", laptop(Laptop::Blade)),
    blade_or(0x02B8, "Blade 18 (2024)", laptop(Laptop::Blade)),
    blade_or(0x02C5, "Blade 14 (2025)", laptop(Laptop::Blade)),
    // No source has a key table for these: cells without names (razer-2.md 9.4).
    blade_or(0x02C6, "Blade 16 (2025)", plain(6, 17)),
    blade_or(0x02C7, "Blade 18 (2025)", plain(6, 19)),
    blade_or(0x02E0, "Blade 16 (2026)", plain(6, 17)),
    blade_or(0x02E1, "Blade 18 (2026)", plain(6, 19)),
    // Headsets on the 90-byte report (razer-2.md 2.3). The Kitty Edition never gets
    // the device mode (section 11).
    Model::new(
        0x0F19,
        "Kraken Kitty Edition",
        Kind::Headset,
        TID_1F,
        row(LEDS_4),
    ),
    Model::new(0x0F03, "Tiamat 7.1 V2", Kind::Headset, TID_3F, row(TIAMAT)),
    // Speakers (razer-2.md 2.6).
    Model::new(
        0x0517,
        "Nommo Chroma",
        Kind::Speaker,
        TID_3F,
        rows(NOMMO_CHROMA, 24),
    ),
    Model::new(0x0518, "Nommo Pro", Kind::Speaker, TID_3F, rows(NOMMO_PRO, 8)),
    Model::new(
        0x0532,
        "Leviathan V2",
        Kind::Speaker,
        TID_1F,
        rows(LEVIATHAN_V2, 9),
    )
    .soundbar(),
    Model::new(
        0x054A,
        "Leviathan V2 X",
        Kind::Speaker,
        TID_1F,
        row(UNDERGLOW_14),
    )
    .soundbar(),
    // razer-2.md 16.1.
    Model::new(
        0x055C,
        "Nommo V2",
        Kind::Speaker,
        TID_1F,
        Layout::Whole(NOMMO_V2),
    )
    .soundbar(),
    Model::new(
        0x055A,
        "Nommo V2 Pro",
        Kind::Speaker,
        TID_1F,
        Layout::Whole(NOMMO_V2),
    )
    .soundbar(),
    // Accessories (razer-2.md 2.7).
    Model::new(0x0215, "Core", Kind::Accessory, TID_FF, row(CORE))
        .alt(TID_3F)
        .standard()
        .standard_brightness(BACKLIGHT),
    Model::new(0x0F1A, "Core X Chroma", Kind::Accessory, TID_1F, row(CORE_X)).alt(TID_3F),
    Model::new(
        0x0F07,
        "Chroma Mug Holder",
        Kind::Accessory,
        TID_FF,
        row(LIGHTS_15),
    )
    .alt(TID_3F)
    .one_row()
    .standard_brightness(BACKLIGHT)
    .device_mode(),
    Model::new(0x0F09, "Chroma HDK", Kind::Strip, TID_3F, rows(CHANNELS_4, 16)),
    Model::new(
        0x0F0E,
        "Chroma PC Case Lighting Kit",
        Kind::Strip,
        TID_3F,
        rows(CHANNELS_2, 16),
    ),
    // 15 LEDs, left to right (razer-2.md 16.5).
    Model::new(
        0x0F0D,
        "Laptop Stand Chroma",
        Kind::Accessory,
        TID_1F,
        row(LIGHTS_15),
    ),
    Model::new(
        0x0F2B,
        "Laptop Stand Chroma V2",
        Kind::Accessory,
        TID_1F,
        row(LIGHTS_15),
    ),
    // razer.md 16.7.
    Model::new(
        0x0F59,
        "Monitor Stand Chroma",
        Kind::Accessory,
        TID_1F,
        Layout::RightToLeft {
            name: "Lights",
            rows: 2,
            cols: 14,
        },
    ),
    Model::new(
        0x0F5A,
        "Laptop Monitor Stand Chroma",
        Kind::Accessory,
        TID_1F,
        Layout::RightToLeft {
            name: "Lights",
            rows: 1,
            cols: 18,
        },
    ),
    Model::new(
        0x0F43,
        "Laptop Cooling Pad",
        Kind::Accessory,
        TID_1F,
        row(LIGHTS_18),
    )
    .frames_only(),
    Model::new(
        0x0F27,
        "Tomahawk Gaming Desktop",
        Kind::Accessory,
        TID_1F,
        rows(TOMAHAWK, 24),
    ),
    Model::new(
        0x0F1D,
        "Mouse Bungee V3 Chroma",
        Kind::Accessory,
        TID_1F,
        row(LIGHTS_8),
    ),
    Model::new(
        0x0F13,
        "Lian Li O11 Dynamic Razer Edition",
        Kind::Accessory,
        TID_1F,
        rows(CHANNELS_4, 16),
    ),
    Model::new(0x0F17, "Tomahawk ATX", Kind::Accessory, TID_1F, row(LIGHTS_20)),
    Model::new(0x0F12, "Raptor 27", Kind::Monitor, TID_1F, row(LIGHTS_12)),
    Model::new(
        0x0F28,
        "Raptor 27 (165 Hz)",
        Kind::Monitor,
        TID_1F,
        row(LIGHTS_12),
    ),
    Model::new(
        0x0F21,
        "Thunderbolt 4 Dock Chroma",
        Kind::Dock,
        TID_1F,
        row(LIGHTS_12),
    )
    .alt(TID_3F)
    .wait(WAIT_MOUSE),
    Model::new(
        0x0F52,
        "Thunderbolt 5 Dock Chroma",
        Kind::Dock,
        TID_3F,
        row(THUNDERBOLT_5),
    ),
    Model::new(
        0x0F1B,
        "Seiren Emote",
        Kind::Accessory,
        TID_3F,
        Layout::Picture,
    ),
];

/// The product with id `pid`.
pub(super) fn find(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.pid == pid)
}

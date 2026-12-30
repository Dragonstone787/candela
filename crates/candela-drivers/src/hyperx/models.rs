//! The products this driver opens, what each speaks and how its interface is
//! found (section 2 of `docs/protocols/hyperx.md`), and the products it never
//! opens (sections 2.2, 2.3, 2.5 and 2.6).

use super::DRIVER;
use super::layout::Board;
use crate::SupportedDevice;
use std::time::Duration;

/// Kingston's vendor id: HyperX products from before HP bought the brand.
pub(super) const KINGSTON: u16 = 0x0951;
/// HP's vendor id: HyperX products since.
pub(super) const HP: u16 = 0x03F0;

/// What a product is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Microphone,
    Keyboard,
    Mouse,
    Mousepad,
    /// The Cloud Flight 2: only its lights are here.
    Headset,
}

/// Variant F (sections 4.1 and 4.2): a start message, then colour messages of
/// sixteen four-byte slots, all feature reports without a report id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stream {
    /// Byte 8 of the start message.
    pub count: u8,
    /// How many colour messages follow it.
    pub messages: u8,
    /// The device's slots: each one below this goes out with its marker.
    pub slots: u16,
    /// The Haste's colour message repeats the count in its byte 8 (SR's form,
    /// open question 1).
    pub count_in_colour: bool,
}

/// Variant R (section 4.3): acknowledged output reports 0x44, twenty colours a
/// chunk, after the identity read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Acked {
    pub chunks: u8,
    /// The slots the chunks carry; the triplets after the last one are 00.
    pub slots: u16,
    /// The LED count the identity reply must report (section 7.1, step 3).
    pub leds: u8,
    /// Another count it may report: the Origins 2 65's 74, until a board has been
    /// seen (section 16.3 c). The slots past the reported count stay 00.
    pub leds_or: Option<u8>,
}

/// Variant P (section 4.4): feature report 7, 264 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Planes {
    /// The red, green and blue key planes; `extra`: then the Elite RGB's block
    /// with its light bar and media keys.
    Keys { extra: bool },
    /// The Surge's ring block.
    Ring,
    /// One message with one colour, or two (the Raid's wheel, then its logo).
    Colour { two: bool },
}

/// Variant D (section 4.5): one zone colour command per zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Zones {
    /// The zone byte of each address, in address order.
    pub zones: &'static [u8],
    /// The zone byte meaning "every zone", for a frame whose zones share a colour.
    pub both: Option<u8>,
    /// The colour again in the second-colour place, as OR and SR's Dart plugin
    /// send it; else 00 there, as SR's Haste Wireless plugin (its only source)
    /// does (section 4.5).
    pub repeat: bool,
    /// The mouse answers the battery read `51` (section 10.3); only such a
    /// mouse is sent the reads.
    pub battery: bool,
}

/// The message family a product speaks (section 2's legend).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Variant {
    F(Stream),
    R(Acked),
    P(Planes),
    D(Zones),
    /// The Origins Core's planar buffer in seven chunks (section 4.6).
    C,
}

/// How one USB id's lighting interface is found (sections 2 and 3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reach {
    /// This interface, on this top-level collection where one is given (usage
    /// page, and usage where given). Without one, on Windows the interface's
    /// collection that declares the variant's report.
    Interface {
        number: i32,
        page: Option<u16>,
        usage: Option<u16>,
    },
    /// This top-level collection (usage page, usage) on whatever interface it is:
    /// the products of section 16.2, for which no interface number is known.
    Collection(u16, u16),
    /// A microphone's interface 0. On Linux it may have no hidraw node: then its
    /// feature reports go out as USB control transfers (section 3.1, question 7).
    Microphone,
    /// Windows: this interface (and collection). Linux: its hidraw node where it
    /// has one, else the fallback (section 3.1, question 6).
    VendorFirst {
        number: i32,
        page: Option<u16>,
        usage: Option<u16>,
        fallback: Fallback,
    },
}

/// Where the feature reports go on Linux when the vendor collection has no
/// hidraw node (section 3.1, OR's choice).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fallback {
    /// Interface 0.
    Interface0,
    /// The node with this top-level collection (usage page, usage).
    Collection(u16, u16),
}

/// What sections 2, 7.4, 8 and 9 say about one product.
#[derive(Debug, PartialEq)]
pub(super) struct Product {
    pub name: &'static str,
    pub kind: Kind,
    pub variant: Variant,
    pub board: Board,
    /// Section 7.4: the frame goes out again when nothing was sent for this long;
    /// `None`: the device keeps its colours.
    pub resend: Option<Duration>,
    /// How often the service calls the keepalive while no frame goes out: to
    /// resend, to see the mute state change, or to read the Dart's events.
    pub tick: Option<Duration>,
    /// Frames a second at most (section 8).
    pub max_fps: f32,
    /// The microphone's audio device (its product id), whose mute report Candela
    /// reads (section 10.1).
    pub mute_from: Option<u16>,
    /// The QuadCast 2's light has no colour: its brightness goes in the red
    /// byte, 00 to F2 (section 9.1).
    pub brightness_only: bool,
    /// The last colour stays until the mouse loses power (section 7.5, open
    /// question 14).
    pub keeps_colour: bool,
    /// A mouse that may sleep on its own (section 7.6).
    pub wireless: bool,
    /// What the hardware list and the device page say about it besides.
    pub note: Option<&'static str>,
}

/// One USB id this driver opens: its product and how its interface is found.
#[derive(Debug, PartialEq)]
pub(super) struct Id {
    pub vid: u16,
    pub pid: u16,
    /// What the hardware list calls it, where it differs from the product's name.
    pub label: Option<&'static str>,
    pub product: &'static Product,
    pub reach: Reach,
}

const fn id(vid: u16, pid: u16, product: &'static Product, reach: Reach) -> Id {
    Id {
        vid,
        pid,
        label: None,
        product,
        reach,
    }
}

const fn labelled(
    vid: u16,
    pid: u16,
    label: &'static str,
    product: &'static Product,
    reach: Reach,
) -> Id {
    Id {
        vid,
        pid,
        label: Some(label),
        product,
        reach,
    }
}

const fn on(number: i32) -> Reach {
    Reach::Interface {
        number,
        page: None,
        usage: None,
    }
}

const fn on_page(number: i32, page: u16) -> Reach {
    Reach::Interface {
        number,
        page: Some(page),
        usage: None,
    }
}

const fn on_usage(number: i32, page: u16, usage: u16) -> Reach {
    Reach::Interface {
        number,
        page: Some(page),
        usage: Some(usage),
    }
}

const fn vendor_first(number: i32, page: Option<u16>, fallback: Fallback) -> Reach {
    Reach::VendorFirst {
        number,
        page,
        usage: None,
        fallback,
    }
}

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Section 7.4: the microphones of variant F want a frame about every 55 ms.
const MIC_EVERY: Duration = ms(55);
/// Section 7.4: 50 ms for most keyboards, mice and mats.
const OFTEN: Duration = ms(50);
/// Section 7.4: a second for the Elite 2, the Raid and the QuadCast 2 S.
const SECOND: Duration = ms(1000);

/// Section 8: a frame every 55 ms works for the microphones; faster isn't
/// described.
const MIC_FPS: f32 = 18.0;
/// Section 8: the QuadCast 2 S takes about 30 frames a second at most.
const QC2S_FPS: f32 = 30.0;
/// Section 8: HO's 20 frames a second for variant R; Candela's cap elsewhere,
/// where no rate is described.
const FPS: f32 = 20.0;

const fn mic(name: &'static str, board: Board) -> Product {
    Product {
        name,
        kind: Kind::Microphone,
        variant: Variant::F(Stream {
            count: 1,
            messages: 1,
            slots: 2,
            count_in_colour: false,
        }),
        board,
        resend: Some(MIC_EVERY),
        tick: Some(MIC_EVERY),
        max_fps: MIC_FPS,
        mute_from: None,
        brightness_only: false,
        keeps_colour: false,
        wireless: false,
        note: None,
    }
}

const fn plain(
    name: &'static str,
    kind: Kind,
    variant: Variant,
    board: Board,
    resend: Duration,
) -> Product {
    Product {
        name,
        kind,
        variant,
        board,
        resend: Some(resend),
        tick: Some(resend),
        max_fps: FPS,
        mute_from: None,
        brightness_only: false,
        keeps_colour: false,
        wireless: false,
        note: None,
    }
}

const fn f(count: u8, slots: u16) -> Variant {
    Variant::F(Stream {
        count,
        messages: count,
        slots,
        count_in_colour: false,
    })
}

/// The identity's LED count is the slot count, as the Rise 75 reports its 103
/// slots rather than its 96 LEDs. Section 7.1 gives it for three products only;
/// for the Haste 2, Haste 2 Mini and Origins 2 65 it is inferred (open question
/// 25), and a device that reports another count isn't driven.
const fn r(chunks: u8, slots: u16) -> Variant {
    Variant::R(Acked {
        chunks,
        slots,
        leds: slots as u8,
        leds_or: None,
    })
}

/// A wireless mouse of variant R (section 7.6). Section 7.4 names only the
/// Haste 2 Core: the Haste 2 and Haste 2 Mini get its rate too (open question
/// 24).
const fn r_mouse(name: &'static str, board: Board) -> Product {
    Product {
        wireless: true,
        ..plain(name, Kind::Mouse, r(1, 1), board, OFTEN)
    }
}

// Microphones (section 2.1).
pub(super) const QUADCAST_S: Product = mic("QuadCast S", Board::QuadCastS);
pub(super) const DUOCAST: Product = mic("DuoCast", Board::DuoCast);
pub(super) const QUADCAST_2: Product = Product {
    mute_from: Some(0x07B4),
    brightness_only: true,
    ..mic("QuadCast 2", Board::QuadCast2)
};
/// Resent every second (section 7.4); the keepalive looks every 250 ms, as OR
/// does, so a mute shows at once.
pub(super) const QUADCAST_2_S: Product = Product {
    tick: Some(ms(250)),
    max_fps: QC2S_FPS,
    mute_from: Some(0x0D84),
    ..plain(
        "QuadCast 2 S",
        Kind::Microphone,
        r(6, 108),
        Board::Columns,
        SECOND,
    )
};

/// The two microphones of section 16.2 have no keepalive time there: they get the
/// QuadCast 2 S's, the one microphone of this variant that has one (open question
/// 36).
pub(super) const SOLOCAST_2_PRO: Product = plain(
    "SoloCast 2 Pro",
    Kind::Microphone,
    r(1, 15),
    Board::FlatRing,
    SECOND,
);
pub(super) const FLIPCAST: Product = plain(
    "FlipCast",
    Kind::Microphone,
    r(1, 13),
    Board::FlipRow,
    SECOND,
);

/// Its lights, through its receiver (section 16.1 of
/// `docs/protocols/hyperx-headsets.md`): slots 0 and 1 the lower and upper zone of
/// the drawing's left cup, 2 and 3 those of the other. When it drops live colours
/// isn't described: the wireless mice's rate (its section 14, question 25).
pub(super) const CLOUD_FLIGHT_2: Product = Product {
    wireless: true,
    ..plain(
        "Cloud Flight 2",
        Kind::Headset,
        r(1, 4),
        Board::EarCups,
        OFTEN,
    )
};

// Keyboards (section 2.2).
pub(super) const ALLOY_ELITE_RGB: Product = plain(
    "Alloy Elite RGB",
    Kind::Keyboard,
    Variant::P(Planes::Keys { extra: true }),
    Board::EliteRgb,
    OFTEN,
);
pub(super) const ALLOY_FPS_RGB: Product = plain(
    "Alloy FPS RGB",
    Kind::Keyboard,
    Variant::P(Planes::Keys { extra: false }),
    Board::FpsRgb,
    OFTEN,
);
pub(super) const ALLOY_ELITE_2: Product = plain(
    "Alloy Elite 2",
    Kind::Keyboard,
    f(9, 144),
    Board::Elite2,
    SECOND,
);
/// 126 slots in OR's nine colour messages, the ninth one black slot (section
/// 9.3).
pub(super) const ALLOY_ORIGINS: Product = plain(
    "Alloy Origins",
    Kind::Keyboard,
    f(9, 126),
    Board::Origins,
    OFTEN,
);
pub(super) const ALLOY_ORIGINS_60: Product = plain(
    "Alloy Origins 60",
    Kind::Keyboard,
    f(5, 71),
    Board::Origins60,
    OFTEN,
);
pub(super) const ALLOY_ORIGINS_65: Product = plain(
    "Alloy Origins 65",
    Kind::Keyboard,
    f(5, 77),
    Board::Origins65,
    OFTEN,
);
pub(super) const ALLOY_ORIGINS_CORE: Product = plain(
    "Alloy Origins Core",
    Kind::Keyboard,
    Variant::C,
    Board::OriginsCore,
    OFTEN,
);
/// 76 slots (section 16.3 c); the 74 of section 9.8 is taken too.
pub(super) const ORIGINS_2_65: Product = plain(
    "Origins 2 65",
    Kind::Keyboard,
    Variant::R(Acked {
        chunks: 4,
        slots: 76,
        leds: 76,
        leds_or: Some(74),
    }),
    Board::Origins2_65,
    OFTEN,
);
pub(super) const ORIGINS_2_PRO_65: Product = plain(
    "Origins 2 Pro 65",
    Kind::Keyboard,
    r(4, 76),
    Board::Origins2Pro65,
    OFTEN,
);
pub(super) const ORIGINS_2_1800: Product = plain(
    "Origins 2 1800",
    Kind::Keyboard,
    r(6, 106),
    Board::Origins2_1800,
    OFTEN,
);
pub(super) const EVE_1800: Product =
    plain("Eve 1800", Kind::Keyboard, r(1, 10), Board::TenZones, OFTEN);
/// Full size; its rate is the Rise 75's.
pub(super) const ALLOY_RISE: Product =
    plain("Alloy Rise", Kind::Keyboard, r(7, 133), Board::Rise, OFTEN);
/// HO sends 20 frames a second; gaps of about 5 s let the keyboard's own
/// lighting back in (section 7.4).
pub(super) const ALLOY_RISE_75: Product = plain(
    "Alloy Rise 75",
    Kind::Keyboard,
    r(6, 103),
    Board::Rise75,
    OFTEN,
);

// Mice (section 2.3).
pub(super) const PULSEFIRE_SURGE: Product = plain(
    "Pulsefire Surge",
    Kind::Mouse,
    Variant::P(Planes::Ring),
    Board::Surge,
    OFTEN,
);
pub(super) const PULSEFIRE_FPS_PRO: Product = plain(
    "Pulsefire FPS Pro",
    Kind::Mouse,
    Variant::P(Planes::Colour { two: false }),
    Board::One("Wheel and logo"),
    OFTEN,
);
pub(super) const PULSEFIRE_CORE: Product = plain(
    "Pulsefire Core",
    Kind::Mouse,
    Variant::P(Planes::Colour { two: false }),
    Board::One("Logo"),
    OFTEN,
);
pub(super) const PULSEFIRE_RAID: Product = plain(
    "Pulsefire Raid",
    Kind::Mouse,
    Variant::P(Planes::Colour { two: true }),
    Board::WheelAndLogo,
    SECOND,
);
/// Zone 10 the wheel, 00 the logo, 20 both (section 4.5). It keeps its colour,
/// so nothing is resent; the keepalive only reads its events and battery.
pub(super) const PULSEFIRE_DART: Product = Product {
    resend: None,
    tick: Some(ms(2000)),
    keeps_colour: true,
    wireless: true,
    ..plain(
        "Pulsefire Dart",
        Kind::Mouse,
        Variant::D(Zones {
            zones: &[0x10, 0x00],
            both: Some(0x20),
            repeat: true,
            battery: true,
        }),
        Board::WheelAndLogo,
        OFTEN,
    )
};
/// SR's form of the Haste's messages (open question 1): 02 in byte 8 of the
/// start message and of its one colour message. Sections 2.3 and 4.2 describe
/// that one message only, though the start message announces 02: nothing more
/// is sent (open question 35).
pub(super) const PULSEFIRE_HASTE: Product = plain(
    "Pulsefire Haste",
    Kind::Mouse,
    Variant::F(Stream {
        count: 2,
        messages: 1,
        slots: 1,
        count_in_colour: true,
    }),
    Board::One("Lights"),
    OFTEN,
);
/// Its one zone goes out as zone 20, "both": section 2 gives it one zone but
/// no zone byte (open question 23).
pub(super) const HASTE_WIRELESS: Product = Product {
    resend: None,
    tick: None,
    keeps_colour: true,
    wireless: true,
    note: Some(
        "Needs firmware 4.1.0.6 or later: older firmware takes its lighting elsewhere, which \
         isn't described.",
    ),
    ..plain(
        "Pulsefire Haste Wireless",
        Kind::Mouse,
        Variant::D(Zones {
            zones: &[0x20],
            both: None,
            repeat: false,
            battery: false,
        }),
        Board::One("Lights"),
        OFTEN,
    )
};
pub(super) const HASTE_2: Product = r_mouse("Pulsefire Haste 2", Board::One("Scroll wheel"));
pub(super) const HASTE_2_S: Product = plain(
    "Pulsefire Haste 2 S",
    Kind::Mouse,
    r(1, 1),
    Board::One("Scroll wheel"),
    OFTEN,
);
pub(super) const HASTE_2_PRO: Product = r_mouse("Pulsefire Haste 2 Pro", Board::One("Lights"));
pub(super) const SAGA: Product = plain("Pulsefire Saga", Kind::Mouse, r(1, 5), Board::Saga, OFTEN);
pub(super) const SAGA_PRO: Product = r_mouse("Pulsefire Saga Pro", Board::One("Scroll wheel"));
pub(super) const HASTE_2_MINI: Product =
    r_mouse("Pulsefire Haste 2 Mini", Board::One("Scroll wheel"));
pub(super) const HASTE_2_CORE: Product =
    r_mouse("Pulsefire Haste 2 Core Wireless", Board::One("Lights"));

// Mousepads (section 2.4).
/// OR's form of the start message (open question 2): 02 in byte 8, two colour
/// messages.
pub(super) const FURY_ULTRA: Product = plain(
    "Fury Ultra",
    Kind::Mousepad,
    f(2, 20),
    Board::FuryUltra,
    OFTEN,
);
/// Two corners (SR; open question 3) in one colour message (sections 2.4 and
/// 9.11), so the start message announces one (open question 29).
pub(super) const PULSEFIRE_MAT: Product = plain(
    "Pulsefire Mat",
    Kind::Mousepad,
    f(1, 2),
    Board::Corners,
    OFTEN,
);
pub(super) const PULSEFIRE_MAT_RGB: Product = plain(
    "Pulsefire Mat RGB",
    Kind::Mousepad,
    f(1, 2),
    Board::Corners,
    OFTEN,
);

/// The usage pages section 2 names.
const FF01: u16 = 0xFF01;
const FF13: u16 = 0xFF13;
const FF00: u16 = 0xFF00;
const FF90: u16 = 0xFF90;

/// Every USB id this driver opens, one row each (section 2).
pub(super) const IDS: &[Id] = &[
    // Microphones: the lighting devices only, never their audio devices.
    id(KINGSTON, 0x171F, &QUADCAST_S, Reach::Microphone),
    id(HP, 0x0F8B, &QUADCAST_S, Reach::Microphone),
    id(HP, 0x068C, &QUADCAST_S, Reach::Microphone),
    id(HP, 0x0294, &QUADCAST_S, Reach::Microphone),
    id(HP, 0x028C, &QUADCAST_S, Reach::Microphone),
    id(HP, 0x048C, &QUADCAST_S, Reach::Microphone),
    id(HP, 0x0D8B, &QUADCAST_S, Reach::Microphone),
    id(HP, 0x098C, &DUOCAST, Reach::Microphone),
    id(HP, 0x09AF, &QUADCAST_2, Reach::Microphone),
    id(HP, 0x02B5, &QUADCAST_2_S, on_usage(1, FF13, 0xFF00)),
    id(HP, 0x01C8, &SOLOCAST_2_PRO, Reach::Collection(FF00, 0x0001)),
    id(HP, 0x0BC0, &FLIPCAST, Reach::Collection(FF00, 0x0001)),
    // Keyboards.
    id(
        KINGSTON,
        0x16BE,
        &ALLOY_ELITE_RGB,
        on_usage(2, FF01, 0x0001),
    ),
    id(KINGSTON, 0x16DC, &ALLOY_FPS_RGB, on_usage(2, FF01, 0x0001)),
    id(
        KINGSTON,
        0x1711,
        &ALLOY_ELITE_2,
        vendor_first(3, Some(FF90), Fallback::Interface0),
    ),
    id(
        HP,
        0x058F,
        &ALLOY_ELITE_2,
        vendor_first(3, Some(FF90), Fallback::Interface0),
    ),
    id(
        KINGSTON,
        0x16E5,
        &ALLOY_ORIGINS,
        vendor_first(3, None, Fallback::Interface0),
    ),
    id(
        HP,
        0x0591,
        &ALLOY_ORIGINS,
        vendor_first(3, Some(FF90), Fallback::Interface0),
    ),
    id(
        KINGSTON,
        0x1734,
        &ALLOY_ORIGINS_60,
        vendor_first(3, None, Fallback::Interface0),
    ),
    id(
        HP,
        0x0C8E,
        &ALLOY_ORIGINS_60,
        vendor_first(3, None, Fallback::Interface0),
    ),
    id(
        HP,
        0x038F,
        &ALLOY_ORIGINS_65,
        vendor_first(3, None, Fallback::Interface0),
    ),
    id(KINGSTON, 0x16E6, &ALLOY_ORIGINS_CORE, on(2)),
    id(HP, 0x098F, &ALLOY_ORIGINS_CORE, on(2)),
    id(HP, 0x0CC2, &ORIGINS_2_65, Reach::Collection(FF90, 0xFF00)),
    id(
        HP,
        0x08C5,
        &ORIGINS_2_PRO_65,
        Reach::Collection(FF00, 0x0001),
    ),
    id(HP, 0x0AC2, &ORIGINS_2_1800, Reach::Collection(FF90, 0xFF00)),
    id(HP, 0x08C2, &EVE_1800, Reach::Collection(FF90, 0xFF00)),
    id(HP, 0x0FA0, &ALLOY_RISE, Reach::Collection(FF90, 0xFF00)),
    id(HP, 0x02A1, &ALLOY_RISE_75, on(2)),
    // Mice.
    id(
        KINGSTON,
        0x16D3,
        &PULSEFIRE_SURGE,
        on_usage(1, FF01, 0x0001),
    ),
    id(HP, 0x0490, &PULSEFIRE_SURGE, on_usage(1, FF01, 0x0001)),
    id(
        KINGSTON,
        0x16D7,
        &PULSEFIRE_FPS_PRO,
        on_usage(1, FF01, 0x0001),
    ),
    id(KINGSTON, 0x16DE, &PULSEFIRE_CORE, on_usage(1, FF01, 0x0001)),
    id(HP, 0x0D8F, &PULSEFIRE_CORE, on_usage(1, FF01, 0x0001)),
    id(KINGSTON, 0x16E4, &PULSEFIRE_RAID, on_usage(1, FF01, 0x0001)),
    labelled(
        KINGSTON,
        0x16E2,
        "Pulsefire Dart (cable)",
        &PULSEFIRE_DART,
        on_page(1, FF13),
    ),
    labelled(
        HP,
        0x088E,
        "Pulsefire Dart (cable)",
        &PULSEFIRE_DART,
        on_page(1, FF13),
    ),
    labelled(
        KINGSTON,
        0x16E1,
        "Pulsefire Dart (receiver)",
        &PULSEFIRE_DART,
        on_page(2, FF00),
    ),
    labelled(
        HP,
        0x068E,
        "Pulsefire Dart (receiver)",
        &PULSEFIRE_DART,
        on_page(2, FF00),
    ),
    // Linux: the Kingston Haste's fallback is the node with the mouse
    // collection, the HP one's interface 0 (section 2.3).
    id(
        KINGSTON,
        0x1727,
        &PULSEFIRE_HASTE,
        vendor_first(3, Some(FF90), Fallback::Collection(0x0001, 0x0002)),
    ),
    id(
        HP,
        0x0F8F,
        &PULSEFIRE_HASTE,
        vendor_first(3, Some(FF90), Fallback::Interface0),
    ),
    id(HP, 0x048E, &HASTE_WIRELESS, on_usage(2, FF00, 0x0001)),
    id(HP, 0x028E, &HASTE_WIRELESS, on_usage(2, FF00, 0x0001)),
    labelled(
        HP,
        0x0B97,
        "Pulsefire Haste 2 (wired)",
        &HASTE_2,
        on_usage(2, FF00, 0x0001),
    ),
    labelled(
        HP,
        0x0D97,
        "Pulsefire Haste 2 (wireless)",
        &HASTE_2,
        on_usage(2, FF00, 0x0001),
    ),
    labelled(
        HP,
        0x0F98,
        "Pulsefire Haste 2 (wireless)",
        &HASTE_2,
        on_usage(2, FF00, 0x0001),
    ),
    labelled(
        HP,
        0x0F97,
        "Pulsefire Haste 2 (wireless)",
        &HASTE_2,
        Reach::Collection(FF00, 0x0001),
    ),
    labelled(
        HP,
        0x0299,
        "Pulsefire Haste 2 (wireless)",
        &HASTE_2,
        Reach::Collection(FF00, 0x0001),
    ),
    id(HP, 0x0BB8, &HASTE_2_S, Reach::Collection(FF90, 0xFF00)),
    id(HP, 0x0AB8, &HASTE_2_S, Reach::Collection(FF90, 0xFF00)),
    labelled(
        HP,
        0x0ABD,
        "Pulsefire Haste 2 Pro (cable)",
        &HASTE_2_PRO,
        Reach::Collection(FF13, 0x0001),
    ),
    labelled(
        HP,
        0x0CBD,
        "Pulsefire Haste 2 Pro (receiver)",
        &HASTE_2_PRO,
        Reach::Collection(FF00, 0x0001),
    ),
    id(HP, 0x0EBE, &SAGA, Reach::Collection(FF90, 0xFF00)),
    labelled(
        HP,
        0x04BF,
        "Pulsefire Saga Pro (cable)",
        &SAGA_PRO,
        Reach::Collection(FF13, 0x0001),
    ),
    labelled(
        HP,
        0x06BF,
        "Pulsefire Saga Pro (receiver)",
        &SAGA_PRO,
        Reach::Collection(FF00, 0x0001),
    ),
    id(HP, 0x0DA0, &HASTE_2_MINI, on_usage(2, FF90, 0xFF00)),
    labelled(
        HP,
        0x0BA0,
        "Pulsefire Haste 2 Mini (wireless)",
        &HASTE_2_MINI,
        on_usage(2, FF90, 0xFF00),
    ),
    id(HP, 0x0AB5, &HASTE_2_CORE, on(2)),
    // Mousepads.
    id(KINGSTON, 0x1705, &FURY_ULTRA, on(0)),
    id(HP, 0x0F8D, &PULSEFIRE_MAT, on_usage(1, FF90, 0xFF00)),
    // Linux: OR opens interface 0; the vendor collection comes first, as for
    // the keyboards (open question 22).
    id(
        KINGSTON,
        0x1741,
        &PULSEFIRE_MAT_RGB,
        Reach::VendorFirst {
            number: 1,
            page: Some(FF90),
            usage: Some(0xFF00),
            fallback: Fallback::Interface0,
        },
    ),
    // The Cloud Flight 2's receivers.
    labelled(
        HP,
        0x0AC1,
        "Cloud Flight 2 (receiver)",
        &CLOUD_FLIGHT_2,
        Reach::Collection(FF90, 0xFF00),
    ),
    labelled(
        HP,
        0x0CC1,
        "Cloud Flight 2 for Xbox (receiver)",
        &CLOUD_FLIGHT_2,
        Reach::Collection(FF90, 0xFF00),
    ),
];

/// Whether an identity reply with these ids is `product`'s: any of its ids, as a
/// receiver may report its mouse's (open question 25), and for the Cloud Flight 2
/// also the headset's own, which is never opened itself.
pub(super) fn reports_as(product: &Product, vid: u16, pid: u16) -> bool {
    IDS.iter()
        .any(|i| i.product.name == product.name && (i.vid, i.pid) == (vid, pid))
        || (product.name == CLOUD_FLIGHT_2.name && vid == HP && matches!(pid, 0x0BC1 | 0x06C1))
}

/// The row of these USB ids.
pub(super) fn find(vid: u16, pid: u16) -> Option<&'static Id> {
    IDS.iter().find(|i| i.vid == vid && i.pid == pid)
}

/// USB ids this driver never opens, and what they are (sections 2.2, 2.3, 2.5
/// and 2.6). The microphones' audio devices are only ever read, for the mute
/// report (section 10.1), and never through this driver's port.
pub(crate) const NEVER_OPEN: &[(u16, u16, &str)] = &[
    (
        KINGSTON,
        0x1729,
        "a mouse sold as Pulsefire FPS Pro whose colour command may be stored",
    ),
    (
        KINGSTON,
        0x16C4,
        "a Cloud Flight headset, whose lights can't be set",
    ),
    (
        KINGSTON,
        0x1723,
        "a Cloud Flight headset, whose lights can't be set",
    ),
    (
        KINGSTON,
        0x171D,
        "the QuadCast S's other USB device, not its lighting",
    ),
    (
        HP,
        0x0EB8,
        "the Alloy Rise 75 Wireless, which the Dynamic Lighting (LampArray) driver drives",
    ),
    (
        HP,
        0x01B9,
        "the Alloy Rise 75 Wireless's receiver, which the Dynamic Lighting (LampArray) driver drives",
    ),
    (HP, 0x07B4, "the QuadCast 2's audio device"),
    (HP, 0x0D84, "the QuadCast 2 S's audio device"),
    (HP, 0x02C8, "the SoloCast 2 Pro's audio device"),
    (HP, 0x09C0, "the FlipCast's audio device"),
    (
        HP,
        0x0BC1,
        "a Cloud Flight 2 headset itself, not its receiver",
    ),
    (
        HP,
        0x06C1,
        "a Cloud Flight 2 headset itself, not its receiver",
    ),
];

/// The microphones' audio devices: nothing is ever written to them (section
/// 2.6). `0951:171D` is probably the QuadCast S's.
pub(super) const AUDIO: &[(u16, u16)] = &[
    (HP, 0x07B4),
    (HP, 0x0D84),
    (HP, 0x02C8),
    (HP, 0x09C0),
    (KINGSTON, 0x171D),
];

/// Why the device with these ids is never opened, if it is one of them.
pub(super) fn never_open(vid: u16, pid: u16) -> Option<&'static str> {
    NEVER_OPEN
        .iter()
        .find(|&&(v, p, _)| (v, p) == (vid, pid))
        .map(|&(_, _, what)| what)
}

/// The row of a device this driver may open, or why it doesn't: by the real USB
/// ids, never by the vendor id alone (section 2.6).
pub(super) fn admit(vid: u16, pid: u16) -> Result<&'static Id, String> {
    if let Some(what) = never_open(vid, pid) {
        return Err(format!(
            "{vid:04x}:{pid:04x} is {what}; the HyperX driver never opens it"
        ));
    }
    find(vid, pid).ok_or_else(|| {
        format!(
            "{vid:04x}:{pid:04x} is no HyperX product the driver knows; it opens only the ids \
             in its own list, as other products share the vendor id"
        )
    })
}

/// The hardware list's entry for `id`: exact USB ids, and the interface (and
/// collection) section 2 names. On Linux the keyboards with a fallback and the
/// microphones match every hidraw node of their ids, and `open` picks the node
/// (or the control link) itself.
const fn entry(id: &Id) -> SupportedDevice {
    let linux = cfg!(target_os = "linux");
    let (interface, usage_page, usage) = match id.reach {
        Reach::Interface {
            number,
            page,
            usage,
        } => (Some(number), page, usage),
        Reach::Collection(page, usage) => (None, Some(page), Some(usage)),
        Reach::Microphone if linux => (None, None, None),
        Reach::Microphone => (Some(0), None, None),
        Reach::VendorFirst { .. } if linux => (None, None, None),
        Reach::VendorFirst {
            number,
            page,
            usage,
            ..
        } => (Some(number), page, usage),
    };
    SupportedDevice {
        driver: DRIVER,
        vendor: "HyperX",
        name: match id.label {
            Some(label) => label,
            None => id.product.name,
        },
        vid: id.vid,
        pid: Some(id.pid),
        interface,
        usage_page,
        usage,
        collection: None,
        experimental: true,
    }
}

/// [`entry`] for every row of [`IDS`].
pub(super) const fn supported() -> [SupportedDevice; IDS.len()] {
    let mut out = [entry(&IDS[0]); IDS.len()];
    let mut i = 1;
    while i < IDS.len() {
        out[i] = entry(&IDS[i]);
        i += 1;
    }
    out
}

/// How long variant R waits for an acknowledgement (section 8).
pub(super) const ACK_MOUSE: Duration = ms(250);
pub(super) const ACK_OTHER: Duration = ms(600);

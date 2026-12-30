//! The devices: section 2.1 of the description (the ids this driver opens, with
//! their message variant, lighting, fans and screen), section 2.4 (the ids it never
//! opens, whatever hands them over) and section 9 (the LEDs of each lighting
//! accessory). Part 2 (`docs/protocols/nzxt-2.md`) adds the Control Hub (its section
//! 2.1), the 2024 Krakens' lighting (4.5), their 512-byte reports (3), the bootloader
//! ids (2.3, 2.4), the LED counts of the RGB Core and Ultra RGB fans (9) and the
//! motherboards' lighting controllers (2.5). Its third check leaves the Kraken Plus 360
//! RGB and the Control Hub Lite unopened (questions 28 and 29) and the Control Hub
//! unlit (question 30).

use super::DRIVER;
use crate::SupportedDevice;

/// NZXT's USB vendor id.
pub(crate) const NZXT: u16 = 0x1E71;
/// The vendor HID collection: the only one opened, on every device (2.1).
pub(crate) const USAGE_PAGE: u16 = 0xFF00;
pub(crate) const USAGE: u16 = 0x0001;
/// The report of the models with [`Model::long`] reports, with its id (part 2,
/// section 3).
pub(crate) const LONG_REPORT: usize = 512;
/// The Kraken 2024 Plus, whose `26 14` no source has tried (part 2, question 4).
pub(crate) const KRAKEN_2024_PLUS: u16 = 0x3014;

/// The message family a device speaks (the reader's labels, section 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Variant {
    /// Kraken X42–X72 and M22: output report 02, status pushed in input report 04.
    A,
    /// Kraken X53/X63/X73: 64-byte messages, pump only, status pushed, lighting on
    /// three channels.
    Bx,
    /// Kraken Z53/Z63/Z73: pump and fan, status on request, one lighting channel.
    Bz,
    /// The Krakens of 2023 and 2024: pump and fan, status on request, other flag
    /// bytes in the duty table.
    Bn,
    /// Smart Device V1 and Grid+ V3: reports 01 to 03 out, status pushed in 04.
    C,
    /// The HUE 2 family: 64-byte messages like B.
    D,
    /// H1 V2: D's fan messages and a status report of its own.
    E,
    /// The Control Hub (part 2, section 4.6): D's fan duty, with a start line, a
    /// firmware read and a status of its own.
    H,
}

impl Variant {
    /// One of the Krakens from the X53 on.
    pub(crate) fn kraken_b(self) -> bool {
        matches!(self, Variant::Bx | Variant::Bz | Variant::Bn)
    }

    /// The Kraken answers a status request (`74 01`) rather than sending its
    /// status by itself.
    pub(crate) fn asks_status(self) -> bool {
        matches!(self, Variant::Bz | Variant::Bn)
    }
}

/// What Candela lights on a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lighting {
    /// Nothing in this version.
    Off,
    /// A: the logo LED and the 8-LED ring, in one frame.
    LogoRing,
    /// BX: the RGB connector (channel 1), the ring (channel 2) and the logo
    /// (channel 3), in per-LED frames.
    KrakenX,
    /// Per-LED frames on up to this many channels, with the accessories of the
    /// `21 03` reply (D and BZ).
    Channels(u8),
    /// C: one chain of HUE+ strips or Aer RGB fans.
    Chain,
    /// The Kraken 2024 Plus's live per-LED message `26 14` (part 2, section 4.5) on
    /// up to this many channels, with the accessories of the `21 03` reply: never the
    /// HUE 2 per-LED messages.
    Live(u8),
    /// The Kraken 2024 Elite's HUE 2 per-LED messages on up to this many channels,
    /// with the accessories of the `21 03` reply: one channel's set at a time, at most
    /// one set a second, and only between its screen's frames (part 2, question 31).
    /// Never `26 14`.
    Paced(u8),
}

impl Lighting {
    /// The device lists its accessories in a `21 03` reply.
    pub(crate) fn asks_accessories(self) -> bool {
        matches!(
            self,
            Lighting::KrakenX | Lighting::Channels(_) | Lighting::Live(_) | Lighting::Paced(_)
        )
    }

    /// Channels a frame may go to (BX's three, or the model's count).
    pub(crate) fn channels(self) -> u8 {
        match self {
            Lighting::KrakenX => 3,
            Lighting::Channels(n) | Lighting::Live(n) | Lighting::Paced(n) => n,
            _ => 0,
        }
    }

    /// Frames go out in the HUE 2 per-LED messages (`22 10`, `22 11`, `22 A0`).
    pub(crate) fn per_led(self) -> bool {
        matches!(
            self,
            Lighting::KrakenX | Lighting::Channels(_) | Lighting::Paced(_)
        )
    }

    /// Frames go out as `26 14`.
    pub(crate) fn live(self) -> bool {
        matches!(self, Lighting::Live(_))
    }

    /// The per-LED sets go out one at a time, at most one a second, between the
    /// screen's frames ([`Lighting::Paced`]).
    pub(crate) fn paced(self) -> bool {
        matches!(self, Lighting::Paced(_))
    }
}

/// What Candela cools with on a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cooling {
    /// No pump or fan control (the M22, the lighting controllers).
    Off,
    /// A Kraken's duty tables: the pump, and the radiator fans where `fan`.
    Kraken { fan: bool },
    /// A controller's fan channels, a direct duty each.
    Fans(u8),
}

impl Cooling {
    /// Fan channels a controller drives directly (C, D, E, H).
    pub(crate) fn fans(self) -> u8 {
        match self {
            Cooling::Fans(n) => n,
            _ => 0,
        }
    }
}

/// One product id of section 2.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Model {
    pub pid: u16,
    pub name: &'static str,
    pub variant: Variant,
    pub lighting: Lighting,
    pub cooling: Cooling,
    /// The side of its square screen in pixels (section 10's fixed sizes), for
    /// the Krakens that have one. Only its size is ever read.
    pub screen: Option<u16>,
    /// Its lighting comes from one source only, where the sources disagree (†).
    pub disputed: bool,
    /// The H1 V2: its pump's speed is read, and the pump can't be set.
    pub pump_reading: bool,
    /// Its HID collection declares 512-byte reports (part 2, section 3): on
    /// Windows every write is 512 bytes, zero-filled.
    pub long: bool,
    /// An NZXT motherboard's lighting controller (part 2, section 2.5): lighting only,
    /// and a channel that reports nothing is a port the user sizes.
    pub board: bool,
}

const fn model(
    pid: u16,
    name: &'static str,
    variant: Variant,
    lighting: Lighting,
    cooling: Cooling,
) -> Model {
    Model {
        pid,
        name,
        variant,
        lighting,
        cooling,
        screen: None,
        disputed: false,
        pump_reading: false,
        long: false,
        board: false,
    }
}

impl Model {
    const fn screen(self, side: u16) -> Model {
        Model {
            screen: Some(side),
            ..self
        }
    }

    const fn disputed(self) -> Model {
        Model {
            disputed: true,
            ..self
        }
    }

    const fn pump_reading(self) -> Model {
        Model {
            pump_reading: true,
            ..self
        }
    }

    const fn long(self) -> Model {
        Model { long: true, ..self }
    }

    const fn board(self) -> Model {
        Model {
            board: true,
            ..self
        }
    }

    /// Whether every write is the whole 512-byte report: of the models with such
    /// reports on Windows (part 2, section 3).
    pub(crate) fn whole_reports(&self, windows: bool) -> bool {
        self.long && windows
    }

    /// Its detection entry: the vendor collection FF00:01 of these ids, whatever
    /// the interface number (2.1). Every entry is experimental: no device of this
    /// family has been tried with Candela yet.
    const fn entry(&self) -> SupportedDevice {
        SupportedDevice {
            driver: DRIVER,
            vendor: "NZXT",
            name: self.name,
            vid: NZXT,
            pid: Some(self.pid),
            interface: None,
            usage_page: Some(USAGE_PAGE),
            usage: Some(USAGE),
            collection: None,
            experimental: true,
        }
    }
}

use Cooling::{Fans, Kraken};
use Lighting::{Chain, Channels, KrakenX, Live, LogoRing, Paced};
use Variant::{A, Bn, Bx, Bz, C, D, E, H};

const KRAKEN_X: &str = "Kraken X53/X63/X73";
const SMART_DEVICE_V2: &str = "Smart Device V2";
const RGB_FAN: &str = "RGB & Fan Controller";
const RGB_FAN_6: &str = "RGB & Fan Controller (6 lighting channels)";
const RGB_2023: &str = "RGB Controller (2023)";
const BOARD: &str = "N7 motherboard lighting";

/// Section 2.1, one row per product id.
pub(crate) const MODELS: &[Model] = &[
    model(
        0x170E,
        "Kraken X42/X52/X62/X72",
        A,
        LogoRing,
        Kraken { fan: true },
    ),
    // No sensors and no cooling: lighting only.
    model(0x1715, "Kraken M22", A, LogoRing, Cooling::Off),
    model(0x2007, KRAKEN_X, Bx, KrakenX, Kraken { fan: false }),
    // A newer id for the same cooler, on the same messages.
    model(0x2014, KRAKEN_X, Bx, KrakenX, Kraken { fan: false }),
    model(
        0x3008,
        "Kraken Z53/Z63/Z73",
        Bz,
        Channels(1),
        Kraken { fan: true },
    )
    .screen(320),
    model(
        0x300E,
        "Kraken 2023",
        Bn,
        Lighting::Off,
        Kraken { fan: true },
    )
    .screen(240),
    // Its light ring isn't described: no lighting.
    model(
        0x300C,
        "Kraken 2023 Elite",
        Bn,
        Lighting::Off,
        Kraken { fan: true },
    )
    .screen(640),
    // B messages for cooling; its ring (channel 1) and RGB header (channel 2) lit
    // with the HUE 2 per-LED messages, as the public driver (OR) lights them, slowly:
    // it drops sets that come faster or while its screen takes frame data (part 2,
    // question 31). One id for the bundles with and without RGB fans.
    model(
        0x3012,
        "Kraken 2024 Elite",
        Bn,
        Paced(2),
        Kraken { fan: true },
    )
    .screen(640)
    .long(),
    // Its three radiator fans on one channel, lit with `26 14` (part 2, 4.5).
    model(
        0x3014,
        "Kraken 2024 Plus",
        Bn,
        Live(1),
        Kraken { fan: true },
    )
    .screen(240)
    .long(),
    model(0x1714, "Smart Device V1", C, Chain, Fans(3)),
    model(0x1711, "Grid+ V3", C, Lighting::Off, Fans(6)),
    model(0x2001, "HUE 2", D, Channels(4), Cooling::Off),
    model(0x2002, "HUE 2 Ambient", D, Channels(2), Cooling::Off),
    model(0x2006, SMART_DEVICE_V2, D, Channels(2), Fans(3)),
    model(0x200D, SMART_DEVICE_V2, D, Channels(2), Fans(3)),
    model(0x200F, SMART_DEVICE_V2, D, Channels(2), Fans(3)),
    model(0x2009, RGB_FAN, D, Channels(2), Fans(3)),
    model(0x200E, RGB_FAN, D, Channels(2), Fans(3)),
    model(0x2010, RGB_FAN, D, Channels(2), Fans(3)),
    // Per-LED frames only: the sources disagree about these three ids' lighting (†).
    model(0x2011, RGB_FAN_6, D, Channels(6), Fans(3)).disputed(),
    model(0x2019, RGB_FAN_6, D, Channels(6), Fans(3)).disputed(),
    model(0x201F, RGB_FAN_6, D, Channels(6), Fans(3)).disputed(),
    model(0x2020, RGB_FAN_6, D, Channels(6), Fans(3)),
    model(0x2012, RGB_2023, D, Channels(3), Cooling::Off),
    model(0x2021, RGB_2023, D, Channels(3), Cooling::Off),
    // The N7 motherboards' controllers (part 2, section 2.5): D's per-LED frames on 2
    // or 6 channels, and no fans, whatever the controller offers (lighting only).
    model(0x2005, BOARD, D, Channels(2), Cooling::Off).board(),
    model(0x200B, BOARD, D, Channels(2), Cooling::Off).board(),
    model(0x201B, "N7 B650E lighting", D, Channels(6), Cooling::Off).board(),
    // Fan 1 is the graphics card's exhaust fan, fan 2 the radiator's; the pump's
    // speed is only read.
    model(0x2015, "H1 V2", E, Lighting::Off, Fans(2)).pump_reading(),
    // Its fans only: no public driver lights it with a message that isn't stored
    // (part 2, question 30).
    model(0x2022, "Control Hub", H, Lighting::Off, Fans(5)).long(),
];

/// The devices this driver opens: the vendor collection of every id of section 2.1.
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

/// Section 2.4: ids this driver never opens, with why.
pub(crate) const NEVER: &[(u16, u16, &str)] = &[
    (
        NZXT,
        BOOTLOADER,
        "the Krakens' bootloader, a firmware state (part 2, section 2.3): cutting standby power \
         for about 30 seconds brings the cooler back",
    ),
    (
        NZXT,
        BOOTLOADER_2026,
        "the Kraken Plus 360 RGB's bootloader, a firmware state (part 2, section 2.4)",
    ),
    (
        NZXT,
        0x3016,
        "the Kraken Plus 360 RGB: no public driver (part 2, question 28)",
    ),
    (
        NZXT,
        0x2029,
        "the Control Hub Lite: no public driver (part 2, question 29)",
    ),
    (
        NZXT,
        0x2023,
        "the N7 Z890's controller (part 2, sections 2.4 and 2.5), in no public source",
    ),
    (
        0x2433,
        0xB200,
        "Asetek's id, on NZXT's older Krakens and other brands' coolers: another protocol",
    ),
    (
        0x7793,
        0x5911,
        "an NZXT E-series power supply: another protocol",
    ),
    (
        0x7793,
        0x5912,
        "an NZXT E-series power supply: another protocol",
    ),
    (
        0x7793,
        0x2500,
        "an NZXT E-series power supply: another protocol",
    ),
];

/// The Krakens' bootloader id (part 2, section 2.3): never opened, never written to.
pub(crate) const BOOTLOADER: u16 = 0x3011;
pub(crate) const BOOTLOADER_2026: u16 = 0x3015;

/// Why `vid:pid` is never opened, if it isn't: the ids of section 2.4, and every
/// other NZXT id that section 2.1 doesn't list.
pub(crate) fn never_opened(vid: u16, pid: u16) -> Option<&'static str> {
    if let Some(&(_, _, why)) = NEVER.iter().find(|&&(v, p, _)| (v, p) == (vid, pid)) {
        return Some(why);
    }
    (vid == NZXT && find(pid).is_none()).then_some("an NZXT product outside this family")
}

/// The model with product id `pid`.
pub(crate) fn find(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.pid == pid)
}

/// What Candela does with a model, for the lists of supported devices
/// ([`crate::listed`]), from its row of [`MODELS`]: its lighting unless it is
/// [`Lighting::Off`], a Kraken's pump, liquid temperature and radiator fans, a
/// controller's fans, and the H1 V2's pump speed, which is only read.
pub(crate) fn driven(pid: u16) -> crate::listing::Driven {
    use crate::Control::{Fans as F, Lighting as L, Pump as P, Readings as R, Temperatures as T};
    use crate::listing::Driven;
    let Some(m) = find(pid) else {
        return Driven::All;
    };
    let lit = m.lighting != Lighting::Off;
    match (lit, m.cooling, m.pump_reading) {
        // A Kraken's pump is set: `pump_reading` is for a controller's.
        (true, Kraken { fan: true }, _) => Driven::All,
        (true, Kraken { fan: false }, _) => Driven::Only(&[L, P, T]),
        (false, Kraken { fan: true }, _) => Driven::Only(&[F, P, T]),
        (false, Kraken { fan: false }, _) => Driven::Only(&[P, T]),
        (true, Fans(_), false) => Driven::Only(&[L, F]),
        (true, Fans(_), true) => Driven::Only(&[L, F, R]),
        (false, Fans(_), false) => Driven::Only(&[F]),
        (false, Fans(_), true) => Driven::Only(&[F, R]),
        (true, Cooling::Off, _) => Driven::Only(&[L]),
        (false, Cooling::Off, _) => Driven::Not,
    }
}

/// What detection found: the device's own ids and collection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
}

/// The model to open a found interface as, after every check of section 2: the
/// device's own ids are those of a row of 2.1 (a device rule can hand any id to a
/// driver, and this one opens no other), none of 2.4, the entry is this driver's
/// entry for those ids, and the interface is the vendor collection FF00:01.
pub(crate) fn admit(found: &Found, entry: &SupportedDevice) -> Result<&'static Model, String> {
    let ids = format!("{:04x}:{:04x}", found.vid, found.pid);
    if let Some(why) = never_opened(found.vid, found.pid) {
        return Err(format!("{DRIVER}: never opens {ids}: {why}"));
    }
    let Some(model) = find(found.pid).filter(|_| found.vid == NZXT) else {
        return Err(format!("{DRIVER}: {ids} isn't one of the devices it knows"));
    };
    if entry.driver != DRIVER || entry.vid != NZXT || entry.pid != Some(model.pid) {
        return Err(format!(
            "{DRIVER}: {ids} was matched as {:04x}:{:04x}; this driver opens each id only as \
             itself",
            entry.vid,
            entry.pid.unwrap_or(0)
        ));
    }
    if (found.usage_page, found.usage) != (USAGE_PAGE, USAGE) {
        return Err(format!(
            "{DRIVER}: {ids}: only the vendor collection FF00:01 is opened, not {:04X}:{:02X}",
            found.usage_page, found.usage
        ));
    }
    Ok(model)
}

/// One lighting accessory of section 9.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Accessory {
    pub id: u8,
    pub name: &'static str,
    /// Its LEDs; `None` where no count is known: the user sets it.
    pub leds: Option<u8>,
    /// The count is a guess (†): the user is told.
    pub guessed: bool,
}

const fn accessory(id: u8, name: &'static str, leds: Option<u8>) -> Accessory {
    Accessory {
        id,
        name,
        leds,
        guessed: false,
    }
}

/// Section 9. Where the sources disagree about a name, either name is shown; the
/// counts are the description's.
pub(crate) const ACCESSORIES: &[Accessory] = &[
    accessory(0x01, "HUE+ LED strip", Some(10)),
    accessory(0x02, "Aer RGB fan", Some(8)),
    accessory(0x04, "HUE 2 LED strip 300 mm", Some(10)),
    accessory(0x05, "HUE 2 LED strip 250 mm", Some(8)),
    accessory(0x06, "HUE 2 LED strip 200 mm", Some(6)),
    // † One source names 07 the cable comb, the other 08, with 14 LEDs.
    accessory(0x07, "HUE 2 cable comb", None),
    accessory(0x08, "HUE 2 cable comb", Some(14)),
    accessory(0x09, "HUE 2 Underglow 300 mm", Some(15)),
    accessory(0x0A, "HUE 2 Underglow 200 mm", Some(10)),
    accessory(0x0B, "Aer RGB 2 120 mm", Some(8)),
    accessory(0x0C, "Aer RGB 2 140 mm", Some(8)),
    accessory(0x10, "Kraken ring", Some(8)),
    accessory(0x11, "Kraken logo", Some(1)),
    accessory(0x13, "F120 RGB", Some(18)),
    accessory(0x14, "F140 RGB", Some(18)),
    accessory(0x15, "F120 RGB Duo", Some(20)),
    accessory(0x16, "F140 RGB Duo", Some(20)),
    // † The name differs between the sources, the count doesn't.
    accessory(0x17, "F120 or F140 RGB Core", Some(8)),
    accessory(0x18, "F140 RGB Core", Some(8)),
    accessory(0x19, "F120 RGB Core (case version)", Some(8)),
    // † 16, two fans of 8: a guess by analogy, no source gives the count (part 2,
    // section 9, question 10).
    Accessory {
        guessed: true,
        ..accessory(0x1B, "F240 RGB Core", Some(16))
    },
    accessory(0x1C, "F280 RGB Core (case version)", Some(16)),
    accessory(0x1D, "F360 RGB Core", Some(24)),
    accessory(0x1E, "Kraken Elite ring", Some(24)),
    accessory(0x1F, "F420 RGB", Some(24)),
    // Three fans of 8 (part 2, section 9).
    accessory(0x2A, "Kraken 2024 Plus fans", Some(24)),
    // The Ultra RGB fans (part 2, section 9), with their zones in [`ultra_parts`].
    accessory(0x2C, "F120 Ultra RGB", Some(32)),
    accessory(0x2D, "F140 Ultra RGB", Some(32)),
    accessory(0x2E, "F240 Ultra RGB", Some(64)),
    accessory(0x2F, "F280 Ultra RGB", Some(64)),
    accessory(0x30, "F360 Ultra RGB", Some(96)),
    accessory(0x32, "F420 Ultra RGB", Some(96)),
];

/// The zones of an Ultra RGB fan or frame in chain order, with their LEDs (part 2,
/// section 9): the outer track, the hubs and, on a frame, the lines between its
/// fans. Where each starts and which way it runs isn't known (question 20), so a
/// zone is a plain row. `None` for every other accessory.
pub(crate) fn ultra_parts(id: u8) -> Option<&'static [(&'static str, usize)]> {
    match id {
        0x2C | 0x2D => Some(&[("track", 24), ("hub", 8)]),
        0x2E | 0x2F => Some(&[("track", 40), ("hubs", 16), ("line", 8)]),
        0x30 | 0x32 => Some(&[("track", 56), ("hubs", 24), ("lines", 16)]),
        _ => None,
    }
}

/// Accessory id `id` of section 9, if it is listed.
pub(crate) fn find_accessory(id: u8) -> Option<&'static Accessory> {
    ACCESSORIES.iter().find(|a| a.id == id)
}

/// The BX's fixed accessories: its ring on channel 2 and its logo on channel 3.
pub(crate) const KRAKEN_RING: u8 = 0x10;
pub(crate) const KRAKEN_LOGO: u8 = 0x11;

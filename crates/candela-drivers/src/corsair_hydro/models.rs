//! The coolers of section 2.2, and the ids of section 2.4 this driver never opens.

use super::DRIVER;
use crate::SupportedDevice;

/// Corsair's USB vendor id.
pub(crate) const CORSAIR: u16 = 0x1B1C;
const VENDOR: &str = "Corsair";
/// The only HID collection of these coolers (section 2.2).
const USAGE_PAGE: u16 = 0xFF00;
const USAGE: u16 = 0x0001;

/// The message family's two variants (section 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Variant {
    /// Two fan channels.
    Hy2,
    /// Three fan channels (the 360 mm H150i models): a second cooling message.
    Hy3,
}

/// One cooler of section 2.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Model {
    pub pid: u16,
    pub name: &'static str,
    pub variant: Variant,
    /// LEDs in all: the pump head's 16, then fan 1's and fan 2's.
    pub leds: u8,
    /// LEDs in each of the two fans (Platinum and Platinum SE only).
    pub fan_leds: u8,
    /// It takes the second LED map. Not on 0c22 and 0c2f (section 7.2: FanControl
    /// sends them only the first; open question 2); every source sends it to the
    /// others, the H150i ELITE among them.
    pub second_map: bool,
    /// The controller reports two fan channels, the kit has one fan (H60i PRO XT).
    /// Which channel it is on, and whether the H60i ELITE has one fan too, is open
    /// question 25: Candela counts no fan on Fan 2.
    pub one_fan: bool,
}

impl Model {
    /// Its fan channels.
    pub fn fan_channels(&self) -> usize {
        match self.variant {
            Variant::Hy2 => 2,
            Variant::Hy3 => 3,
        }
    }
}

const fn model(pid: u16, name: &'static str, variant: Variant, leds: u8, fan_leds: u8) -> Model {
    Model {
        pid,
        name,
        variant,
        leds,
        fan_leds,
        second_map: true,
        one_fan: false,
    }
}

const fn pump_only(pid: u16, name: &'static str, variant: Variant) -> Model {
    model(pid, name, variant, 16, 0)
}

const fn first_map_only(m: Model) -> Model {
    Model {
        second_map: false,
        ..m
    }
}

const fn one_fan(m: Model) -> Model {
    Model { one_fan: true, ..m }
}

use Variant::{Hy2, Hy3};

/// The coolers of section 2.2, one row per product id.
pub(crate) const MODELS: &[Model] = &[
    model(0x0C17, "H115i RGB PLATINUM", Hy2, 24, 4),
    model(0x0C18, "H100i RGB PLATINUM", Hy2, 24, 4),
    model(0x0C19, "H100i RGB PLATINUM SE", Hy2, 48, 16),
    one_fan(pump_only(0x0C29, "H60i RGB PRO XT", Hy2)),
    one_fan(pump_only(0x0C30, "H60i RGB PRO XT", Hy2)),
    pump_only(0x0C20, "H100i RGB PRO XT", Hy2),
    pump_only(0x0C2D, "H100i RGB PRO XT", Hy2),
    pump_only(0x0C21, "H115i RGB PRO XT", Hy2),
    pump_only(0x0C2E, "H115i RGB PRO XT", Hy2),
    first_map_only(pump_only(0x0C22, "H150i RGB PRO XT", Hy3)),
    first_map_only(pump_only(0x0C2F, "H150i RGB PRO XT", Hy3)),
    // "H60i RGB ELITE" to one source; Corsair sells no cooler of that name.
    pump_only(0x0C34, "Hydro cooler (0c34)", Hy2),
    pump_only(0x0C35, "H100i RGB ELITE", Hy2),
    pump_only(0x0C40, "H100i RGB ELITE (white)", Hy2),
    pump_only(0x0C36, "H115i RGB ELITE", Hy2),
    pump_only(0x0C37, "H150i RGB ELITE", Hy3),
    pump_only(0x0C41, "H150i RGB ELITE (white)", Hy3),
];

/// Ids this driver never opens, whatever a device rule says (section 2.4): Asetek
/// coolers (some named PLATINUM by one source, but another protocol), CoolIT
/// coolers and the Corsair ONE.
pub(crate) const NEVER: [u16; 12] = [
    0x0C02, 0x0C03, 0x0C04, 0x0C07, 0x0C08, 0x0C09, 0x0C0A, 0x0C12, 0x0C13, 0x0C14, 0x0C15, 0x0C16,
];

/// The devices this driver opens: interface 0, the vendor collection FF00:01, of
/// every id of section 2.2. Every entry is experimental: none of these coolers has
/// been tried with Candela yet.
pub const SUPPORTED: &[SupportedDevice] = &entries::<{ MODELS.len() }>();

const fn entry(m: &Model) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name: m.name,
        vid: CORSAIR,
        pid: Some(m.pid),
        interface: Some(0),
        usage_page: Some(USAGE_PAGE),
        usage: Some(USAGE),
        collection: None,
        experimental: true,
    }
}

const fn entries<const N: usize>() -> [SupportedDevice; N] {
    let mut out = [entry(&MODELS[0]); N];
    let mut i = 0;
    while i < N {
        out[i] = entry(&MODELS[i]);
        i += 1;
    }
    out
}

/// The model of product id `pid`, if it is one of section 2.2.
pub(crate) fn model_of(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.pid == pid)
}

/// The model to open a found interface as, after every check: never one of
/// [`NEVER`]; the device's own ids are a row of section 2.2 (a device rule can hand
/// any id to a driver, and this one opens no other); the entry is this driver's own
/// for those ids; the interface is the vendor collection.
pub(crate) fn admit(
    vid: u16,
    pid: u16,
    usage: (u16, u16),
    entry: &SupportedDevice,
) -> Result<&'static Model, String> {
    let ids = format!("{vid:04x}:{pid:04x}");
    if vid == CORSAIR && NEVER.contains(&pid) {
        return Err(format!(
            "{DRIVER}: {ids} is an Asetek or CoolIT cooler or a Corsair ONE, with another protocol: never opened"
        ));
    }
    let Some(model) = model_of(pid).filter(|_| vid == CORSAIR) else {
        return Err(format!("{DRIVER}: {ids} isn't one of the coolers it knows"));
    };
    if entry.driver != DRIVER || entry.vid != CORSAIR || entry.pid != Some(pid) {
        return Err(format!(
            "{DRIVER}: {ids} was matched as another device; this driver opens each id only as itself"
        ));
    }
    if usage != (USAGE_PAGE, USAGE) {
        return Err(format!(
            "{DRIVER}: {ids}: only the vendor collection FF00:01 is opened, not {:04X}:{:02X}",
            usage.0, usage.1
        ));
    }
    Ok(model)
}

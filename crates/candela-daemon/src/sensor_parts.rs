//! Which part of the PC each sensor reading belongs to: the processor, a
//! graphics card, the memory, the cooling, the motherboard, a device... One part
//! gathers every source that reads it, so a graphics card's driver readings, its
//! ASUS Power Detector+, a WireView on its power cable and its lighting's update
//! rate are one part, each reading still saying its source.
//!
//! The readings of one source for one piece of hardware are a *source group*,
//! keyed by the start of their ids (`nvml/pci-1-0-0`, `wireview/1A2B3C4D5E6F`,
//! `hwmon/k10temp-pci-00c3`, a device's id). Candela puts each group in a part
//! by these rules (docs/develop/api/sensors.md, "Parts"):
//!
//! - **Processor** (`cpu`): the system source's CPU load and clocks, the CPU
//!   temperature chips (k10temp, coretemp, zenpower...), RAPL, PawnIO, and
//!   HWiNFO's or LibreHardwareMonitor's CPU.
//! - **Graphics card** (`gpu:pci-<bus>-<device>-<function>`): by its PCI place,
//!   whichever source reads it (NVML, Windows' GPU counters, ADL, ASUS Power
//!   Detector+, hwmon's amdgpu and nouveau chips); a graphics card's lighting by
//!   the PCI place in its id, else by its model ("RTX 5090") when one card has
//!   that model; HWiNFO's and LibreHardwareMonitor's GPUs by their model too.
//! - **WireView** (a power meter on a 12V-2x6 cable): the only graphics card that
//!   isn't integrated; with several, a part of its own until the user says which
//!   card's cable it is on (nothing it reads tells the cards apart). A source
//!   that joins a card by its model does so only when one card has that model.
//!   Such a group, left on its own because two or more cards would fit, is
//!   marked (`pick`) so the page asks.
//! - **Memory** (`memory`): the system's memory and swap, the DIMMs' temperature
//!   chips, and memory lighting.
//! - **Motherboard** (`board`): its Super I/O chip (hwmon or PawnIO), ACPI's
//!   temperatures, and motherboard lighting.
//! - A **device** Candela drives (`dev:<id>`): its own readings and its update
//!   rate, as a cooler, a fan hub, a power supply or another device by its kind;
//!   a USB device's hwmon chip with the same name joins it.
//! - **Calculated** (`calculated`): the calculated sensors.
//! - A **drive** (`drive:<model>-<hash>`): what Candela reads of it, and its hwmon
//!   chip, HWiNFO's and LibreHardwareMonitor's readings by its model, when one drive
//!   has that model (or the chip has the drive's number too). The **volumes**
//!   (`volumes`) are one part.
//! - A **network adapter** (`net:<adapter>`).
//! - Anything else: a part of its own per source group (`src:<group>`).
//!
//! The user can move a source group to another part, or to a part of its own
//! (`sensor_parts` in the settings, by group key); the service applies it, so
//! every page sees the same parts. A choice that names a part that isn't there
//! now is kept and waits; meanwhile Candela decides. Each group lists the parts
//! it may go to (`targets`): parts of its own kind (a graphics card's sources and
//! a WireView: graphics cards; a cooler's chip: devices), never the calculated
//! sensors.
//!
//! Graphics cards are told apart by their PCI address, never by name: two cards
//! of one model are two parts, each with its address and, where the system
//! names it, its slot (`gpu_slots.rs`). The user can name each card, put one
//! first and see them as one panel on the overview (`graphics_cards` in the
//! settings, by part key; [`GraphicsCards`]).
//!
//! A graphics card measured by more than one source has one headline power, from
//! the most direct measurement ([`power`]): the WireView (the cable), then ASUS
//! Power Detector+ (the card's 12V-2x6 connector), then the driver (the whole
//! board, the PCIe slot's share included, often estimated). The others are shown
//! beside it with how far they differ; the cable and the connector measure the
//! same current, so a gap between them larger than [`ALLOWED_PCT`] (and
//! [`ALLOWED_W`]) is marked.

use crate::state::{AppState, SensorEntry, lock};
use candela_core::{DeviceKind, SensorKind, SensorReading};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

/// The choice that gives a source group a part of its own.
pub const OWN: &str = "own";
/// Most choices kept in the settings.
pub const MAX_CHOICES: usize = 256;
/// Longest group or part key, bytes.
pub const MAX_KEY: usize = 200;
/// One choice of the user's: a source group's key and the part it goes to (a
/// part's key or [`OWN`]). Both 1 to [`MAX_KEY`] bytes with no space around
/// them; the calculated sensors (`calc`) stay together.
pub fn check_choice(group: &str, part: &str) -> Result<(), String> {
    for (what, key) in [("group", group), ("part", part)] {
        if key.is_empty() || key.len() > MAX_KEY {
            return Err(format!("{what} must be 1 to {MAX_KEY} bytes"));
        }
        if key.trim() != key || key.chars().any(char::is_control) {
            return Err(format!("{what} {key:?} has spaces around it or control characters"));
        }
    }
    if group == "calc" {
        return Err("the calculated sensors stay together".into());
    }
    Ok(())
}

/// All the choices, as `PUT /api/sensors/parts` keeps them: each one checked by
/// [`check_choice`], at most [`MAX_CHOICES`]. The whole-setup import refuses the
/// sensors' part with this.
pub fn check(choices: &BTreeMap<String, String>) -> Result<(), String> {
    if choices.len() > MAX_CHOICES {
        return Err(format!("at most {MAX_CHOICES} choices"));
    }
    for (group, part) in choices {
        check_choice(group, part)?;
    }
    Ok(())
}

/// Drops the choices [`check`] would refuse (and any past [`MAX_CHOICES`]), so a
/// settings file edited by hand still starts. Returns the groups dropped.
pub fn clean(choices: &mut BTreeMap<String, String>) -> Vec<String> {
    let mut dropped = Vec::new();
    let mut kept = 0;
    choices.retain(|group, part| {
        let ok = kept < MAX_CHOICES && check_choice(group, part).is_ok();
        if ok {
            kept += 1;
        } else {
            dropped.push(group.clone());
        }
        ok
    });
    dropped
}

/// The user's settings for graphics cards, by part key (`gpu:pci-1-0-0`, the
/// card's PCI address): a name for each, which comes first, and whether the
/// overview shows them as one panel. A name is kept with the model of the card
/// it was given to: a card of another model in that slot later keeps its own
/// name, and a card moved to another slot gets the automatic name there (its
/// old entry stays, harmless, until it is taken back).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct GraphicsCards {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, CardName>,
    /// Part keys, first first; cards not listed follow in Candela's order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    /// The overview shows one "Graphics cards" panel for all of them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub as_one: bool,
}

/// A card's name and the model it was given to (`rtx 3090`; empty: any).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct CardName {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
}

/// Most cards named or ordered.
pub const MAX_CARDS: usize = 32;
/// Longest card name, characters.
pub const MAX_CARD_NAME: usize = 64;

impl GraphicsCards {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    /// The user's name for the card at `key` whose automatic name is `auto`:
    /// none when it was given to a card of another model.
    pub fn name_of(&self, key: &str, auto: &str) -> Option<&str> {
        let n = self.names.get(key)?;
        // Names without a model ("Demo NVIDIA GPU") don't tell cards apart.
        let other = gpu_model(auto).is_some_and(|now| !n.model.is_empty() && n.model != now);
        (!other).then_some(n.name.as_str())
    }
}

/// The model a card's name is kept with: "rtx 3090" (empty without one).
pub fn card_model(auto: &str) -> String {
    gpu_model(auto).unwrap_or_default()
}

/// A graphics card's part key (`gpu:pci-<bus>-<device>-<function>`) as
/// numbers, where it is one.
pub fn card_pci(key: &str) -> Option<(u8, u8, u8)> {
    let mut n = key.strip_prefix("gpu:pci-")?.split('-');
    let bus = n.next()?.parse::<u8>().ok()?;
    let device = n.next()?.parse::<u8>().ok().filter(|d| *d < 32)?;
    let function = n.next()?.parse::<u8>().ok().filter(|f| *f < 8)?;
    (n.next().is_none() && key == gpu_key(bus.into(), device.into(), function.into())).then_some((bus, device, function))
}

/// A card's name: 1 to [`MAX_CARD_NAME`] characters, no spaces around it, no
/// control characters.
pub fn check_card_name(name: &str) -> Result<(), String> {
    let n = name.chars().count();
    if n == 0 || n > MAX_CARD_NAME {
        return Err(format!("a card's name must be 1 to {MAX_CARD_NAME} characters"));
    }
    if name.trim() != name || name.chars().any(char::is_control) {
        return Err(format!("card name {name:?} has spaces around it or control characters"));
    }
    Ok(())
}

/// The graphics cards' settings as `PUT /api/sensors/cards` keeps them: card
/// keys that are PCI addresses, names checked by [`check_card_name`], models of
/// at most [`MAX_CARD_NAME`] characters, an order without repeats, at most
/// [`MAX_CARDS`] of each. The whole-setup import refuses the sensors' part with
/// this.
pub fn check_cards(c: &GraphicsCards) -> Result<(), String> {
    if c.names.len() > MAX_CARDS || c.order.len() > MAX_CARDS {
        return Err(format!("at most {MAX_CARDS} graphics cards"));
    }
    for (key, n) in &c.names {
        card_pci(key).ok_or_else(|| format!("{key:?} isn't a graphics card's key (gpu:pci-<bus>-<device>-<function>)"))?;
        check_card_name(&n.name)?;
        if n.model.chars().count() > MAX_CARD_NAME || n.model.chars().any(char::is_control) {
            return Err(format!("the model of {key:?} is too long or has control characters"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    for key in &c.order {
        card_pci(key).ok_or_else(|| format!("{key:?} isn't a graphics card's key (gpu:pci-<bus>-<device>-<function>)"))?;
        if !seen.insert(key) {
            return Err(format!("{key:?} is twice in the order"));
        }
    }
    Ok(())
}

/// Drops what [`check_cards`] would refuse, so a settings file edited by hand
/// still starts. Returns what was dropped.
pub fn clean_cards(c: &mut GraphicsCards) -> Vec<String> {
    let mut dropped = Vec::new();
    let mut kept = 0;
    c.names.retain(|key, n| {
        let ok = kept < MAX_CARDS
            && card_pci(key).is_some()
            && check_card_name(&n.name).is_ok()
            && n.model.chars().count() <= MAX_CARD_NAME
            && !n.model.chars().any(char::is_control);
        if ok {
            kept += 1;
        } else {
            dropped.push(format!("name of {key}"));
        }
        ok
    });
    let mut seen = std::collections::HashSet::new();
    c.order.retain(|key| {
        let ok = seen.len() < MAX_CARDS && card_pci(key).is_some() && seen.insert(key.clone());
        if !ok {
            dropped.push(format!("order: {key}"));
        }
        ok
    });
    dropped
}

/// Two measurements of the same connector are marked when they are further
/// apart than this share of the larger one and than [`ALLOWED_W`]. Neither the
/// WireView nor Power Detector+ states its accuracy, so this is a plain margin,
/// wide enough for two shunt meters that each err by a few per cent.
pub const ALLOWED_PCT: f64 = 5.0;
/// The least gap marked, W, so a few watts at idle aren't.
pub const ALLOWED_W: f64 = 10.0;

/// What kind of part it is, in the order the parts are listed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    Processor,
    GraphicsCard,
    Memory,
    Cooling,
    Fans,
    Power,
    Board,
    Storage,
    Network,
    Device,
    #[default]
    Other,
    Calculated,
}

/// A device Candela drives, as the rules need it.
#[derive(Clone, Debug)]
pub struct DeviceFacts {
    pub id: String,
    /// Its name as the user sees it (renamed or the driver's).
    pub name: String,
    pub kind: DeviceKind,
}

/// The readings of one source for one piece of hardware.
#[derive(Clone, Debug, Serialize)]
pub struct Group {
    /// `nvml/pci-1-0-0`, `wireview/1A2B3C4D5E6F`, a device's id, `calc`.
    pub key: String,
    /// The source's short name: "NVML", "WireView", "Power Detector+"...
    pub source: &'static str,
    /// The hardware its first reading names.
    pub hardware: String,
    /// The part Candela puts it in.
    pub auto: String,
    /// The user's choice: a part's key or [`OWN`]; `None`: as Candela decides.
    pub chosen: Option<String>,
    /// The part it is in now.
    pub part: String,
    /// The user can move it (not the calculated sensors).
    pub movable: bool,
    /// The parts it may go to besides its own and Candela's choice: those of
    /// its kind ([`targets`]).
    pub targets: Vec<String>,
    /// Left on its own because two or more graphics cards would fit and nothing
    /// it reads says which: the page asks the user.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pick: bool,
}

/// A part with its source groups.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Part {
    pub key: String,
    pub name: String,
    pub kind: PartKind,
    /// A graphics card integrated in the processor.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub integrated: bool,
    /// Its source groups' keys, in the order of the readings.
    pub groups: Vec<String>,
    /// Their sources' short names, each once.
    pub sources: Vec<&'static str>,
    /// A graphics card's PCI address (`01:00.0`; the domain only when not 0000).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pci: Option<String>,
    /// The board's name for its slot, where the system gives one (`PCIEX16_1`,
    /// or Linux's number for a hotplug slot).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
    /// Candela's name for it when the user named it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_name: Option<String>,
    /// Only sources left on their own for the user to place ([`Group::pick`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unplaced: bool,
}

impl Part {
    /// Where it sits, for people: the slot's name (a number as "Slot 2"), else
    /// the PCI address.
    pub fn place(&self) -> Option<String> {
        match &self.slot {
            Some(s) if s.chars().any(char::is_alphabetic) => Some(s.clone()),
            Some(s) => Some(format!("Slot {s}")),
            None => self.pci.clone(),
        }
    }
}

/// Where a source group goes before anyone chooses.
#[derive(Clone, Debug)]
struct Rule {
    /// Its own part: key, kind, and how good a name its hardware is for the part
    /// (lower first).
    home: (String, PartKind, u8),
    /// A part it joins where there is one.
    link: Link,
}

#[derive(Clone, Debug, PartialEq)]
enum Link {
    None,
    /// The one graphics card of this model ("rtx 5090").
    GpuModel(String),
    /// The WireView rule (module docs).
    WireView,
    /// A part with this key (`memory`, `board`).
    Part(&'static str),
    /// The device with this name (a USB device's hwmon chip).
    DeviceNamed(String),
    /// The drive with this name.
    DriveNamed(String),
}

/// The parts of the readings, with their source groups.
#[derive(Clone, Debug, Default)]
pub struct Parts {
    pub parts: Vec<Part>,
    pub groups: Vec<Group>,
    /// Reading id → its group's index.
    of: HashMap<String, usize>,
    /// Part key → its index.
    index: HashMap<String, usize>,
    /// Two or more graphics cards (not integrated ones) with a PCI address:
    /// their titles say where each sits.
    pub several_cards: bool,
}

/// Source prefixes whose groups are their ids' first two segments.
const TWO_SEGMENTS: &[&str] = &[
    "system",
    "nvml",
    "d3dkmt",
    "adl",
    "asus_power",
    "wireview",
    "hwmon",
    "powercap",
    "pawnio",
    "hwinfo",
    "superio",
    "drive",
    "volume",
    "net",
];

/// A device's update rate reading (`candela/<device>/update_rate`).
pub fn is_update_rate(id: &str) -> bool {
    id.starts_with("candela/") && id.ends_with("/update_rate")
}

/// The device whose readings these are: its own (`<device id>/…`) or its update
/// rate's.
fn device_of<'a>(id: &str, devices: &'a [DeviceFacts]) -> Option<&'a DeviceFacts> {
    let own = |rest: &str| {
        devices.iter().find(|d| {
            rest.strip_prefix(d.id.as_str())
                .is_some_and(|r| r.starts_with('/'))
        })
    };
    if is_update_rate(id) {
        let dev = &id["candela/".len()..id.len() - "/update_rate".len()];
        return devices.iter().find(|d| d.id == dev);
    }
    own(id)
}

/// The source group key of a reading.
pub fn group_key(id: &str, devices: &[DeviceFacts]) -> String {
    if id.starts_with("calc/") {
        return "calc".into();
    }
    if is_update_rate(id) {
        return id[..id.len() - "/update_rate".len()].to_string();
    }
    if let Some(d) = device_of(id, devices) {
        return d.id.clone();
    }
    let prefix = id.split('/').next().unwrap_or_default();
    let n = if TWO_SEGMENTS.contains(&prefix) {
        2
    } else if prefix == "lhm" {
        3
    } else {
        return id.rsplit_once('/').map_or(id, |(g, _)| g).to_string();
    };
    id.split('/').take(n).collect::<Vec<_>>().join("/")
}

/// The source's short name, by the reading's id.
fn source_of(id: &str, device: bool) -> &'static str {
    if id.starts_with("calc/") {
        return "Calculated";
    }
    if is_update_rate(id) {
        return "Candela";
    }
    if device {
        return "Device";
    }
    match id.split('/').next().unwrap_or_default() {
        "system" | "drive" | "volume" | "net" => "System",
        "nvml" => "NVML",
        "d3dkmt" => "Windows",
        "adl" => "AMD ADL",
        "asus_power" => "Power Detector+",
        "wireview" => "WireView",
        "hwmon" if id.starts_with("hwmon/wireview") => "WireView",
        "hwmon" => "hwmon",
        "powercap" => "RAPL",
        "pawnio" => "PawnIO",
        "hwinfo" => "HWiNFO",
        "lhm" => "LibreHardwareMonitor",
        "superio" => "Super I/O",
        _ => "Other",
    }
}

/// A part key for a graphics card at this PCI place.
fn gpu_key(bus: u32, device: u32, function: u32) -> String {
    format!("gpu:pci-{bus}-{device}-{function}")
}

/// `pci-1-0-0` (decimal, as NVML, the GPU counters, ADL and Power Detector+ key
/// their cards) as a part key.
fn gpu_key_of_decimal(key: &str) -> Option<String> {
    let mut n = key
        .strip_prefix("pci-")?
        .split('-')
        .map(|x| x.parse::<u32>().ok());
    let (b, d, f) = (n.next()??, n.next()??, n.next()??);
    Some(gpu_key(b, d, f))
}

/// hwmon's `pci-0300` (bus and device-function, hexadecimal) as a part key.
fn gpu_key_of_hwmon(bus_key: &str) -> Option<String> {
    let hex = bus_key.strip_prefix("pci-")?;
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(gpu_key(v >> 8, (v & 0xff) >> 3, v & 7))
}

/// The PCI place in a graphics card lighting's id (`asus_ene_gpu:pci-01:00.0`).
fn gpu_key_of_device(id: &str) -> Option<String> {
    let at = id.find("pci-")? + 4;
    let addr: String = id[at..]
        .chars()
        .take_while(|c| c.is_ascii_hexdigit() || *c == ':' || *c == '.')
        .collect();
    let (bus, rest) = addr.split_once(':')?;
    let (dev, func) = rest.split_once('.')?;
    let hex = |s: &str| u32::from_str_radix(s, 16).ok();
    Some(gpu_key(hex(bus)?, hex(dev)?, hex(func.get(..1)?)?))
}

/// A graphics card's model in its name, lower case: "rtx 5090", "rx 7900 xtx",
/// "arc a770"; `None` without one.
pub fn gpu_model(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty() && !matches!(*w, "r" | "tm"))
        .collect();
    let at = words
        .iter()
        .position(|w| matches!(*w, "rtx" | "gtx" | "rx" | "arc" | "gt" | "quadro"))?;
    let number = words
        .get(at + 1)
        .filter(|w| w.chars().any(|c| c.is_ascii_digit()))?;
    let mut model = format!("{} {number}", words[at]);
    for w in words.iter().skip(at + 2) {
        if matches!(*w, "ti" | "super" | "xt" | "xtx" | "gre") {
            model.push(' ');
            model.push_str(w);
        } else {
            break;
        }
    }
    Some(model)
}

/// A name with only its letters and digits, lower case, for comparing.
fn plain(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The same hardware by name: equal, or one inside the other (at least 6
/// letters, so "Corsair Commander Pro" and "Commander PRO" match).
fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (plain(a), plain(b));
    let (short, long) = if a.len() <= b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    short.len() >= 6 && long.contains(short.as_str())
}

fn looks_cpu(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "ryzen",
        "threadripper",
        "epyc",
        "xeon",
        "intel core",
        "core i",
        "core ultra",
        "cpu",
    ]
    .iter()
    .any(|w| n.contains(w))
}

fn looks_gpu(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    gpu_model(&n).is_some()
        || ["geforce", "radeon", "gpu", "graphics"]
            .iter()
            .any(|w| n.contains(w))
}

/// A device's kind of part when it is a part of its own.
fn device_kind(kind: DeviceKind) -> PartKind {
    match kind {
        DeviceKind::Cooler => PartKind::Cooling,
        DeviceKind::Fan => PartKind::Fans,
        DeviceKind::PowerSupply => PartKind::Power,
        DeviceKind::Memory => PartKind::Memory,
        DeviceKind::Gpu => PartKind::GraphicsCard,
        DeviceKind::Motherboard => PartKind::Board,
        _ => PartKind::Device,
    }
}

/// The kind of part a hwmon chip of a USB device is, by its name, when it is a
/// part of its own.
fn usb_chip_kind(name: &str) -> PartKind {
    let n = name.to_ascii_lowercase();
    if [
        "kraken", "cooler", "liquid", "hydro", "aio", "galahad", "capellix", "elite",
    ]
    .iter()
    .any(|w| n.contains(w))
    {
        PartKind::Cooling
    } else if ["psu", "power supply", "hx1", "rm1", "ax1"]
        .iter()
        .any(|w| n.contains(w))
    {
        PartKind::Power
    } else if ["commander", "fan", "hub", "controller", "grid"]
        .iter()
        .any(|w| n.contains(w))
    {
        PartKind::Fans
    } else {
        PartKind::Device
    }
}

/// The rule for a source group, from its key and its first reading.
fn rule(group: &str, r: &SensorReading, device: Option<&DeviceFacts>) -> Rule {
    let home = |key: &str, kind: PartKind, rank: u8| (key.to_string(), kind, rank);
    let own = |kind: PartKind| (format!("src:{group}"), kind, 0);
    let plain_rule = |h| Rule {
        home: h,
        link: Link::None,
    };
    if group == "calc" {
        return plain_rule(home("calculated", PartKind::Calculated, 0));
    }
    if let Some(d) = device {
        let dev = (format!("dev:{}", d.id), device_kind(d.kind), 0);
        return match d.kind {
            DeviceKind::Gpu => match gpu_key_of_device(&d.id) {
                Some(key) => plain_rule((key, PartKind::GraphicsCard, 0)),
                None => Rule {
                    link: gpu_model(&d.name).map_or(Link::None, Link::GpuModel),
                    home: dev,
                },
            },
            DeviceKind::Memory => Rule {
                home: dev,
                link: Link::Part("memory"),
            },
            DeviceKind::Motherboard => Rule {
                home: dev,
                link: Link::Part("board"),
            },
            _ => plain_rule(dev),
        };
    }
    let mut segments = group.split('/');
    let prefix = segments.next().unwrap_or_default();
    let key = segments.next().unwrap_or_default();
    match prefix {
        "system" => match key {
            "cpu" => plain_rule(home("cpu", PartKind::Processor, 0)),
            "mem" | "swap" => plain_rule(home("memory", PartKind::Memory, 0)),
            _ => plain_rule(own(PartKind::Other)),
        },
        "powercap" => plain_rule(home("cpu", PartKind::Processor, 3)),
        "pawnio" => plain_rule(home("cpu", PartKind::Processor, 2)),
        "superio" => plain_rule(home("board", PartKind::Board, 2)),
        "nvml" | "d3dkmt" | "adl" | "asus_power" => match gpu_key_of_decimal(key) {
            // ASUS's name is the board's ("ROG Astral RTX 5090 OC"), the driver's
            // the chip's.
            Some(k) => plain_rule((
                k,
                PartKind::GraphicsCard,
                if prefix == "asus_power" { 1 } else { 2 },
            )),
            None => plain_rule(own(PartKind::GraphicsCard)),
        },
        "wireview" => Rule {
            home: own(PartKind::Power),
            link: Link::WireView,
        },
        "hwmon" => {
            let chip = key.split('-').next().unwrap_or(key);
            let bus = key.find("-pci-").map(|at| &key[at + 1..]);
            match chip {
                "k10temp" | "coretemp" | "zenpower" | "zenergy" | "k8temp" | "fam15h_power"
                | "via_cputemp" | "amd_energy" => plain_rule(home("cpu", PartKind::Processor, 1)),
                "amdgpu" | "radeon" | "nouveau" | "i915" | "xe" => {
                    match bus.and_then(gpu_key_of_hwmon) {
                        Some(k) => plain_rule((k, PartKind::GraphicsCard, 2)),
                        None => plain_rule(own(PartKind::GraphicsCard)),
                    }
                }
                "spd5118" | "jc42" | "ee1004" => plain_rule(home("memory", PartKind::Memory, 1)),
                "nvme" | "drivetemp" => Rule {
                    home: own(PartKind::Storage),
                    link: Link::DriveNamed(r.hardware.clone()),
                },
                "acpitz" => plain_rule(home("board", PartKind::Board, 3)),
                c if c.starts_with("wireview") => Rule {
                    home: own(PartKind::Power),
                    link: Link::WireView,
                },
                _ if r.hardware.starts_with("Motherboard") => {
                    plain_rule(home("board", PartKind::Board, 2))
                }
                _ if key.contains("-hid-") => Rule {
                    home: own(usb_chip_kind(&r.hardware)),
                    link: Link::DeviceNamed(r.hardware.clone()),
                },
                _ => plain_rule(own(PartKind::Other)),
            }
        }
        "hwinfo" | "lhm" => {
            let hw = r.hardware.as_str();
            let lhm_kind = if prefix == "lhm" { key } else { "" };
            let gpu = || {
                let name = hw.split(": ").nth(1).unwrap_or(hw);
                Rule {
                    home: own(PartKind::GraphicsCard),
                    link: gpu_model(name).map_or(Link::None, Link::GpuModel),
                }
            };
            if lhm_kind.starts_with("gpu-") || hw.starts_with("GPU [#") {
                gpu()
            } else if matches!(lhm_kind, "amdcpu" | "intelcpu")
                || hw.starts_with("CPU [#")
                || looks_cpu(hw)
            {
                plain_rule(home("cpu", PartKind::Processor, 4))
            } else if looks_gpu(hw) {
                gpu()
            } else if matches!(lhm_kind, "ram" | "memory")
                || hw.to_ascii_lowercase().contains("memory")
            {
                plain_rule(home("memory", PartKind::Memory, 4))
            } else if matches!(lhm_kind, "lpc" | "motherboard" | "mainboard")
                || hw.to_ascii_lowercase().contains("motherboard")
            {
                plain_rule(home("board", PartKind::Board, 4))
            } else if matches!(lhm_kind, "nvme" | "hdd" | "ssd" | "storage")
                || hw.starts_with("S.M.A.R.T.")
                || hw.starts_with("Drive:")
            {
                Rule {
                    home: own(PartKind::Storage),
                    link: Link::DriveNamed(hw.to_string()),
                }
            } else if lhm_kind == "nic" || hw.starts_with("Network:") {
                plain_rule(own(PartKind::Network))
            } else {
                plain_rule(own(PartKind::Other))
            }
        }
        "drive" => plain_rule((format!("drive:{key}"), PartKind::Storage, 0)),
        "volume" => plain_rule(home("volumes", PartKind::Storage, 0)),
        "net" => plain_rule((format!("net:{key}"), PartKind::Network, 0)),
        _ => plain_rule(own(PartKind::Other)),
    }
}

/// Where a source group's link leads now, if anywhere.
fn follow(
    link: &Link,
    homes: &BTreeMap<String, Home>,
    groups: &[(String, Rule)],
    devices: &[DeviceFacts],
) -> Option<String> {
    let cards = || {
        homes
            .iter()
            .filter(|(_, h)| h.kind == PartKind::GraphicsCard && h.from_source)
    };
    match link {
        Link::None => None,
        Link::Part(key) => homes.contains_key(*key).then(|| (*key).to_string()),
        Link::GpuModel(model) => {
            let same: Vec<&String> = cards()
                .filter(|(_, h)| h.models.iter().any(|m| m == model))
                .map(|(k, _)| k)
                .collect();
            (same.len() == 1).then(|| same[0].clone())
        }
        Link::WireView => {
            // Nothing a WireView reads names the card: only the one there is.
            let discrete: Vec<&String> = cards().filter(|(_, h)| !h.integrated).map(|(k, _)| k).collect();
            (discrete.len() == 1).then(|| discrete[0].clone())
        }
        Link::DeviceNamed(name) => {
            let dev = devices.iter().find(|d| same_name(&d.name, name))?;
            // The device's own part, or where its link leads.
            let (_, rule) = groups.iter().find(|(g, _)| *g == dev.id)?;
            Some(follow(&rule.link, homes, groups, devices).unwrap_or_else(|| rule.home.0.clone()))
        }
        Link::DriveNamed(name) => {
            let drives = || homes.iter().filter(|(k, _)| k.starts_with("drive:"));
            // hwmon numbers the drives of one model as Candela does; the others don't.
            if let Some((k, _)) = drives().find(|(_, h)| h.name == *name) {
                return Some(k.clone());
            }
            let same: Vec<&String> = drives().filter(|(_, h)| same_name(unnumbered(&h.name), name)).map(|(k, _)| k).collect();
            (same.len() == 1).then(|| same[0].clone())
        }
    }
}

/// "Samsung SSD 990 PRO 2TB #2" without its number.
fn unnumbered(name: &str) -> &str {
    match name.rsplit_once(" #") {
        Some((model, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => model,
        _ => name,
    }
}

/// Whether a link found no part because two or more graphics cards would fit
/// (not because there is none).
fn ambiguous(link: &Link, homes: &BTreeMap<String, Home>) -> bool {
    let cards = || {
        homes
            .iter()
            .filter(|(_, h)| h.kind == PartKind::GraphicsCard && h.from_source)
    };
    match link {
        Link::GpuModel(model) => cards().filter(|(_, h)| h.models.iter().any(|m| m == model)).count() > 1,
        Link::WireView => cards().filter(|(_, h)| !h.integrated).count() > 1,
        _ => false,
    }
}

/// The kinds of part a source group may go to, by its rule: a graphics card's
/// sources and a WireView to graphics cards, a device's (a cooler, a fan hub, a
/// power supply) to devices, the processor's, the memory's and the board's to
/// theirs; a source Candela doesn't know anywhere but the calculated sensors.
fn target_kinds(rule: &Rule) -> &'static [PartKind] {
    use PartKind as P;
    if matches!(rule.link, Link::WireView | Link::GpuModel(_)) {
        return &[P::GraphicsCard];
    }
    match rule.home.1 {
        P::GraphicsCard => &[P::GraphicsCard],
        P::Processor => &[P::Processor],
        P::Memory => &[P::Memory],
        P::Board => &[P::Board],
        P::Storage => &[P::Storage],
        P::Network => &[P::Network],
        P::Cooling | P::Fans | P::Power | P::Device => &[P::Cooling, P::Fans, P::Power, P::Device],
        P::Calculated => &[],
        P::Other => &[
            P::Processor,
            P::GraphicsCard,
            P::Memory,
            P::Cooling,
            P::Fans,
            P::Power,
            P::Board,
            P::Storage,
            P::Network,
            P::Device,
            P::Other,
        ],
    }
}

/// What the rules know of a home part while linking.
#[derive(Debug, Default)]
struct Home {
    kind: PartKind,
    /// Made by a source that reads the hardware (not only a link's fallback).
    from_source: bool,
    integrated: bool,
    models: Vec<String>,
    /// The hardware its first reading names.
    name: String,
}

impl Parts {
    /// The parts of `readings`, with the user's `chosen` parts by group key
    /// and the graphics cards' names and order (`cards`).
    pub fn find(
        readings: &[&SensorReading],
        devices: &[DeviceFacts],
        chosen: &BTreeMap<String, String>,
        cards: &GraphicsCards,
    ) -> Self {
        // The groups in the order of their first reading, with that reading.
        let mut order: Vec<(String, &SensorReading)> = Vec::new();
        let mut of = HashMap::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        for r in readings {
            let g = group_key(&r.id, devices);
            let i = *at.entry(g.clone()).or_insert_with(|| {
                order.push((g, r));
                order.len() - 1
            });
            of.insert(r.id.clone(), i);
        }
        let rules: Vec<(String, Rule)> = order
            .iter()
            .map(|(g, r)| (g.clone(), rule(g, r, device_of(&r.id, devices))))
            .collect();
        // The parts the sources make themselves, with what linking needs.
        let mut homes: BTreeMap<String, Home> = BTreeMap::new();
        for ((_, rule), (_, r)) in rules.iter().zip(&order) {
            if rule.link != Link::None {
                continue;
            }
            let h = homes.entry(rule.home.0.clone()).or_default();
            h.kind = rule.home.1;
            h.from_source = true;
            if h.name.is_empty() {
                h.name = r.hardware.clone();
            }
            if rule.home.1 == PartKind::GraphicsCard {
                h.integrated |= candela_sensors::looks_integrated(&r.hardware);
                let name =
                    device_of(&r.id, devices).map_or(r.hardware.as_str(), |d| d.name.as_str());
                if let Some(m) = gpu_model(name)
                    && !h.models.contains(&m)
                {
                    h.models.push(m);
                }
            }
        }
        let autos: Vec<String> = rules
            .iter()
            .map(|(_, rule)| {
                follow(&rule.link, &homes, &rules, devices).unwrap_or_else(|| rule.home.0.clone())
            })
            .collect();
        // The user's choices, where the part chosen is there.
        let known: std::collections::HashSet<&String> = autos.iter().collect();
        let mut groups: Vec<Group> = Vec::with_capacity(order.len());
        for (((g, r), auto), (_, rule)) in order.iter().zip(&autos).zip(&rules) {
            let movable = g != "calc";
            let choice = chosen.get(g).filter(|_| movable).cloned();
            let part = match choice.as_deref() {
                Some(OWN) => format!("src:{g}"),
                Some(p) if known.contains(&p.to_string()) && p != "calculated" => p.to_string(),
                _ => auto.clone(),
            };
            let device = device_of(&r.id, devices).is_some() && !is_update_rate(&r.id);
            // Left on its own only because several cards would fit: the page asks.
            let pick = movable && choice.is_none() && *auto == rule.home.0 && ambiguous(&rule.link, &homes);
            groups.push(Group {
                key: g.clone(),
                source: source_of(&r.id, device),
                hardware: device_of(&r.id, devices)
                    .map_or_else(|| r.hardware.clone(), |d| d.name.clone()),
                auto: auto.clone(),
                chosen: choice,
                part,
                movable,
                targets: Vec::new(),
                pick,
            });
        }
        // The parts, each named by its best-named group.
        let mut parts: Vec<Part> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        let mut best: Vec<u8> = Vec::new();
        for (gi, g) in groups.iter().enumerate() {
            let rule = &rules[gi].1;
            let own_part = g.part == rule.home.0 || g.part == format!("src:{}", g.key);
            // A graphics card's lighting names the card it joins by its model:
            // the user's name for the board.
            let lighting =
                matches!(rule.link, Link::GpuModel(_)) && g.part == g.auto && g.source == "Candela";
            let rank = if own_part {
                rule.home.2
            } else if lighting {
                0
            } else {
                u8::MAX
            };
            let kind = if own_part {
                rule.home.1
            } else {
                homes.get(&g.part).map_or(rule.home.1, |h| h.kind)
            };
            let i = *index.entry(g.part.clone()).or_insert_with(|| {
                parts.push(Part {
                    key: g.part.clone(),
                    name: g.hardware.clone(),
                    kind,
                    integrated: false,
                    groups: Vec::new(),
                    sources: Vec::new(),
                    pci: None,
                    slot: None,
                    auto_name: None,
                    unplaced: true,
                });
                best.push(u8::MAX);
                parts.len() - 1
            });
            let p = &mut parts[i];
            if (own_part || lighting) && rank < best[i] {
                best[i] = rank;
                p.name = g.hardware.clone();
                p.kind = kind;
            }
            p.groups.push(g.key.clone());
            p.unplaced &= g.pick;
            if !p.sources.contains(&g.source) {
                p.sources.push(g.source);
            }
            if p.kind == PartKind::GraphicsCard && homes.get(&p.key).is_some_and(|h| h.integrated) {
                p.integrated = true;
            }
        }
        for p in &mut parts {
            p.name = match p.kind {
                PartKind::Calculated => "Calculated".into(),
                PartKind::Memory if p.key == "memory" && p.name.is_empty() => "Memory".into(),
                _ if p.name.trim().is_empty() => "Unknown hardware".into(),
                _ => p.name.clone(),
            };
            // A graphics card by its PCI address: where it sits, and the user's name.
            if p.kind == PartKind::GraphicsCard
                && let Some((bus, device, function)) = card_pci(&p.key)
            {
                p.pci = Some(crate::gpu_slots::address(crate::gpu_slots::Bdf {
                    domain: 0,
                    bus,
                    device,
                    function,
                }));
                if let Some(mine) = cards.name_of(&p.key, &p.name) {
                    p.auto_name = Some(std::mem::replace(&mut p.name, mine.to_string()));
                }
            }
        }
        // Parts of one name are numbered, in the order of their keys; graphics
        // cards with an address are told apart by it instead.
        let mut names: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, p) in parts.iter().enumerate() {
            if p.pci.is_none() {
                names.entry(p.name.clone()).or_default().push(i);
            }
        }
        for list in names.values().filter(|l| l.len() > 1) {
            let mut sorted = list.clone();
            sorted.sort_by(|a, b| parts[*a].key.cmp(&parts[*b].key));
            for (n, i) in sorted.into_iter().enumerate() {
                parts[i].name = format!("{} #{}", parts[i].name, n + 1);
            }
        }
        // Listed by kind, then as they came; graphics cards in the user's order.
        let first = |key: &str| cards.order.iter().position(|k| k == key).unwrap_or(usize::MAX);
        let mut sorted: Vec<usize> = (0..parts.len()).collect();
        sorted.sort_by_key(|&i| (parts[i].kind, first(&parts[i].key), i));
        let parts: Vec<Part> = sorted.into_iter().map(|i| parts[i].clone()).collect();
        // What each group may go to: the parts of its kind but its own and Candela's.
        for (g, (_, rule)) in groups.iter_mut().zip(&rules) {
            if !g.movable {
                continue;
            }
            let kinds = target_kinds(rule);
            let wireview = rule.link == Link::WireView;
            let own = format!("src:{}", g.key);
            g.targets = parts
                .iter()
                .filter(|p| kinds.contains(&p.kind) && p.key != g.auto && p.key != own)
                .filter(|p| !(wireview && p.integrated))
                .filter(|p| !p.key.starts_with("src:") || p.kind == PartKind::GraphicsCard)
                .filter(|p| p.key != "volumes")
                .map(|p| p.key.clone())
                .collect();
            // The part chosen stays listed, whatever its kind.
            if g.part != g.auto && g.part != own && !g.targets.contains(&g.part) {
                g.targets.push(g.part.clone());
            }
        }
        let several_cards = parts
            .iter()
            .filter(|p| p.kind == PartKind::GraphicsCard && !p.integrated && p.pci.is_some())
            .count()
            > 1;
        let index = parts
            .iter()
            .enumerate()
            .map(|(i, p)| (p.key.clone(), i))
            .collect();
        Self {
            parts,
            groups,
            of,
            index,
            several_cards,
        }
    }

    /// A part's name with where it sits when there are several graphics cards
    /// ("NVIDIA GeForce RTX 3090 · PCIEX16_1"); the name alone otherwise.
    pub fn title(&self, p: &Part) -> String {
        match p.place() {
            Some(place) if self.several_cards && p.kind == PartKind::GraphicsCard && !p.integrated => {
                format!("{} · {place}", p.name)
            }
            _ => p.name.clone(),
        }
    }

    /// Sets each graphics card's place: its address (with its domain) and slot.
    pub fn place_cards(&mut self, find: impl Fn(u8, u8, u8) -> crate::gpu_slots::Place) {
        for p in &mut self.parts {
            if p.kind != PartKind::GraphicsCard {
                continue;
            }
            if let Some((b, d, f)) = card_pci(&p.key) {
                let place = find(b, d, f);
                p.pci = Some(place.address);
                p.slot = place.slot;
            }
        }
    }

    /// A reading's part and source group.
    pub fn of(&self, id: &str) -> Option<(&Part, &Group)> {
        let g = &self.groups[*self.of.get(id)?];
        Some((&self.parts[*self.index.get(&g.part)?], g))
    }

    /// A part by its key.
    pub fn part(&self, key: &str) -> Option<&Part> {
        self.index.get(key).map(|&i| &self.parts[i])
    }

    /// A reading's `part` in `GET /api/sensors`.
    pub fn reading_json(&self, id: &str) -> Value {
        match self.of(id) {
            Some((p, g)) => {
                json!({ "key": p.key, "name": self.title(p), "kind": p.kind, "source": g.source, "group": g.key })
            }
            None => Value::Null,
        }
    }
}

/// What a power reading of a graphics card measures, in the order its headline
/// is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Measures {
    /// The 12V-2x6 cable, by a meter on it (WireView).
    Cable,
    /// The card's 12V-2x6 connector, by the card's own monitoring (ASUS Power
    /// Detector+).
    Connector,
    /// The whole board as the driver reports it: the PCIe slot's share too, and
    /// often an estimate.
    Board,
}

/// What a power reading measures, by its id; `None`: not a power measurement of
/// the card (a limit, a pin's share, a total as another program counts it).
pub fn measures(id: &str) -> Option<Measures> {
    let (group, attr) = id.rsplit_once('/')?;
    let prefix = group.split('/').next()?;
    match (prefix, attr) {
        ("wireview", "power") => Some(Measures::Cable),
        ("hwmon", "power1") if group.starts_with("hwmon/wireview") => Some(Measures::Cable),
        ("asus_power", "power") => Some(Measures::Connector),
        ("nvml" | "d3dkmt", "power") | ("adl", "board_power") => Some(Measures::Board),
        ("hwmon", "power1")
            if group.starts_with("hwmon/amdgpu") || group.starts_with("hwmon/nouveau") =>
        {
            Some(Measures::Board)
        }
        _ => None,
    }
}

/// One measurement of a card's power, beside the headline.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PowerSource {
    pub id: String,
    pub source: &'static str,
    pub measures: Measures,
    pub value: f64,
    /// Its difference from the headline, W and % of the headline (`None` for
    /// the headline itself).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delta_w: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delta_pct: Option<f64>,
    /// It measures what the headline does (the cable and the connector).
    pub same: bool,
    /// The gap allowed between them, W.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_w: Option<f64>,
    /// Further from the headline than allowed.
    pub too_far: bool,
}

/// A part's power: the headline, every measurement with its difference, and the
/// margin between those that measure the same.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Power {
    /// The headline reading's id.
    pub headline: String,
    pub value: f64,
    pub sources: Vec<PowerSource>,
    /// The largest gap between the headline and a measurement of the same,
    /// W; `None` with nothing to compare.
    pub margin_w: Option<f64>,
    pub too_far: bool,
}

/// The gap allowed between two measurements of the same connector.
pub fn allowed_w(a: f64, b: f64) -> f64 {
    (a.abs().max(b.abs()) * ALLOWED_PCT / 100.0).max(ALLOWED_W)
}

/// A difference to two decimals: the readings' own noise is larger.
fn hundredths(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// The power of a part from its readings (`None` without a power measurement).
pub fn power<'a>(
    readings: impl IntoIterator<Item = (&'a SensorReading, &'static str)>,
) -> Option<Power> {
    let mut found: Vec<(Measures, &SensorReading, &'static str)> = readings
        .into_iter()
        .filter(|(r, _)| r.value.is_finite())
        .filter_map(|(r, source)| Some((measures(&r.id)?, r, source)))
        .collect();
    found.sort_by_key(|(m, _, _)| *m);
    let (head_m, head, _) = *found.first()?;
    let mut margin: Option<f64> = None;
    let mut too_far = false;
    let sources = found
        .iter()
        .map(|&(m, r, source)| {
            if std::ptr::eq(r, head) {
                return PowerSource {
                    id: r.id.clone(),
                    source,
                    measures: m,
                    value: r.value,
                    delta_w: None,
                    delta_pct: None,
                    same: true,
                    allowed_w: None,
                    too_far: false,
                };
            }
            let delta = hundredths(r.value - head.value);
            let pct = if head.value.abs() > f64::EPSILON {
                hundredths(delta * 100.0 / head.value)
            } else {
                0.0
            };
            let same = m != Measures::Board && head_m != Measures::Board;
            let allowed = same.then(|| hundredths(allowed_w(head.value, r.value)));
            let far = allowed.is_some_and(|a| delta.abs() > a);
            if same {
                margin = Some(margin.unwrap_or(0.0).max(delta.abs()));
                too_far |= far;
            }
            PowerSource {
                id: r.id.clone(),
                source,
                measures: m,
                value: r.value,
                delta_w: Some(delta),
                delta_pct: Some(pct),
                same,
                allowed_w: allowed,
                too_far: far,
            }
        })
        .collect();
    Some(Power {
        headline: head.id.clone(),
        value: head.value,
        sources,
        margin_w: margin,
        too_far,
    })
}

/// The roles of a part's key figures by its kind, in order.
fn roles(kind: PartKind) -> &'static [&'static str] {
    match kind {
        PartKind::Processor => &["temperature", "load", "power", "clock"],
        PartKind::GraphicsCard => &["temperature", "load", "power", "clock"],
        PartKind::Memory => &["load", "used", "free"],
        PartKind::Cooling => &["coolant", "pump", "fan"],
        PartKind::Power => &["power", "current", "voltage"],
        PartKind::Storage => &["temperature", "read", "write"],
        PartKind::Network => &["down", "up"],
        _ => &[],
    }
}

/// The friendly signal that takes this role's reading on this kind of part.
fn alias_for(kind: PartKind, role: &str) -> Option<&'static str> {
    Some(match (kind, role) {
        (PartKind::Processor, "temperature") => "cpu.temp",
        (PartKind::Processor, "load") => "cpu.load",
        (PartKind::Processor, "power") => "cpu.power",
        (PartKind::Processor, "clock") => "cpu.clock",
        (PartKind::GraphicsCard, "temperature") => "gpu.temp",
        (PartKind::GraphicsCard, "load") => "gpu.load",
        (PartKind::GraphicsCard, "clock") => "gpu.clock",
        (PartKind::Memory, "load") => "mem.load",
        (PartKind::Storage, "temperature") => "disk.temp",
        (PartKind::Storage, "read") => "disk.read",
        (PartKind::Storage, "write") => "disk.write",
        (PartKind::Network, "down") => "net.down",
        (PartKind::Network, "up") => "net.up",
        _ => return None,
    })
}

fn has(label: &str, words: &[&str]) -> bool {
    let l = label.to_ascii_lowercase();
    words.iter().any(|w| l.contains(w))
}

/// The reading that plays `role` on a part of `kind` among its readings, when
/// no friendly signal says.
fn pick<'a>(kind: PartKind, role: &str, list: &[&'a SensorReading]) -> Option<&'a SensorReading> {
    use SensorKind as K;
    let find = |k: K, want: &[&str], not: &[&str]| {
        list.iter()
            .copied()
            .filter(|r| r.kind == k && !has(&r.label, not) && !is_update_rate(&r.id))
            .find(|r| want.is_empty() || has(&r.label, want))
    };
    let not_board = ["limit", "board:", "thermal map", "pin ", "#"];
    match (kind, role) {
        (PartKind::Processor, "temperature") => {
            find(K::Temperature, &["tctl", "tdie", "package", "cpu"], &[])
                .or_else(|| find(K::Temperature, &[], &[]))
        }
        (PartKind::Processor, "load") => find(K::Load, &["total"], &["#"]),
        (PartKind::Processor, "power") => {
            find(K::Power, &["package"], &[]).or_else(|| find(K::Power, &[], &["limit"]))
        }
        (PartKind::Processor, "clock") => find(K::Clock, &["average"], &[]),
        (PartKind::GraphicsCard, "temperature") => find(
            K::Temperature,
            &["core", "gpu", "edge"],
            &["memory", "hot spot", "junction", "board:", "thermal map"],
        )
        .or_else(|| find(K::Temperature, &[], &not_board)),
        (PartKind::GraphicsCard, "load") => find(
            K::Load,
            &["gpu core", "core"],
            &["memory", "video", "fan", "vram", "bus", "pin"],
        )
        .or_else(|| {
            list.iter()
                .copied()
                .find(|r| r.kind == K::Load && r.label.eq_ignore_ascii_case("gpu"))
        }),
        (PartKind::GraphicsCard, "clock") => find(K::Clock, &["core", "graphics"], &["memory"]),
        (PartKind::Memory, "load") => find(K::Load, &["memory"], &["swap", "virtual", "vram"]),
        (PartKind::Memory, "used") => find(K::Data, &["used"], &["swap", "virtual", "vram"]),
        (PartKind::Memory, "free") => {
            find(K::Data, &["avail", "free"], &["swap", "virtual", "vram"])
        }
        (PartKind::Cooling, "coolant") => {
            find(K::Temperature, &["coolant", "liquid", "water"], &[])
                .or_else(|| find(K::Temperature, &[], &[]))
        }
        (PartKind::Cooling, "pump") => find(K::Fan, &["pump"], &[]),
        (PartKind::Cooling, "fan") => find(K::Fan, &[], &["pump"]),
        (PartKind::Power, "power") => {
            find(K::Power, &["total", "output", "power"], &["pin", "limit"])
        }
        (PartKind::Power, "current") => find(K::Current, &["total"], &["pin"]),
        (PartKind::Storage, "temperature") => find(K::Temperature, &[], &["limit"]),
        (PartKind::Storage, "read") => find(K::Throughput, &["read"], &[]),
        (PartKind::Storage, "write") => find(K::Throughput, &["write"], &[]),
        (PartKind::Network, "down") => find(K::Throughput, &["download"], &[]),
        (PartKind::Network, "up") => find(K::Throughput, &["upload"], &[]),
        (PartKind::Power, "voltage") => find(K::Voltage, &["average", "12v", "input"], &["pin"]),
        _ => None,
    }
}

/// A part's key figure: the reading that plays a role on it and the history
/// name that keeps that reading (a friendly signal when it takes exactly that
/// reading, else `sensor:<id>`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Figure {
    pub role: &'static str,
    pub id: String,
    pub history: String,
}

/// A part's key figures: the friendly signal's reading where the signal comes
/// from this part, else the reading the names point to; a graphics card's power
/// is its headline power.
pub fn figures(
    kind: PartKind,
    list: &[&SensorReading],
    from: &HashMap<String, Vec<String>>,
    power: Option<&Power>,
) -> Vec<Figure> {
    let history = |id: &str| {
        from.iter()
            .find(|(name, ids)| ids.len() == 1 && ids[0] == id && !candela_sensors::is_worked_out(name))
            .map_or_else(|| format!("sensor:{id}"), |(name, _)| name.clone())
    };
    let mut out = Vec::new();
    for &role in roles(kind) {
        let alias = alias_for(kind, role)
            .and_then(|a| from.get(a))
            .filter(|ids| ids.len() == 1)
            .map(|ids| ids[0].clone());
        let id = if kind == PartKind::GraphicsCard && role == "power" {
            power.map(|p| p.headline.clone())
        } else {
            alias
                .filter(|id| list.iter().any(|r| r.id == *id))
                .or_else(|| pick(kind, role, list).map(|r| r.id.clone()))
        };
        if let Some(id) = id
            && !out.iter().any(|f: &Figure| f.id == id)
        {
            out.push(Figure {
                role,
                history: history(&id),
                id,
            });
        }
    }
    out
}

/// The devices as the rules need them.
pub fn devices(state: &AppState) -> Vec<DeviceFacts> {
    let snaps = state.devices.snapshot();
    let cfg = lock(&state.config);
    snaps
        .into_iter()
        .map(|d| DeviceFacts {
            name: cfg.device(&d.info.id).name.unwrap_or(d.info.name),
            id: d.info.id,
            kind: d.info.kind,
        })
        .collect()
}

/// The readings now (update rates only with `rates`), their parts, and where
/// each friendly signal comes from.
pub struct View {
    pub entries: Vec<SensorEntry>,
    pub parts: Parts,
    pub from: HashMap<String, Vec<String>>,
    pub rates: bool,
}

impl View {
    /// The sensor table now, its readings in the service's order (hardware,
    /// kind, label); the update rates as the developer setting says.
    pub fn now(state: &AppState) -> Self {
        Self::with(state, false)
    }

    /// The same, with every update rate when `all` (for pickers, which offer
    /// them whatever the setting).
    pub fn with(state: &AppState, all: bool) -> Self {
        let (chosen, cards, rates, demo) = {
            let c = lock(&state.config);
            (
                c.sensor_parts.clone(),
                c.graphics_cards.clone(),
                all || c.developer.show_update_rates,
                state.overrides.demo(&c),
            )
        };
        let devices = devices(state);
        let mut entries: Vec<SensorEntry> = lock(&state.sensors)
            .entries
            .values()
            .map(|(e, _)| e.clone())
            .collect();
        entries.sort_by(|a, b| {
            (&a.reading.hardware, a.reading.kind, &a.reading.label).cmp(&(
                &b.reading.hardware,
                b.reading.kind,
                &b.reading.label,
            ))
        });
        let all: Vec<SensorReading> = entries.iter().map(|e| e.reading.clone()).collect();
        let from: HashMap<String, Vec<String>> =
            candela_sensors::alias_sources(&all).into_iter().collect();
        if !rates {
            entries.retain(|e| !is_update_rate(&e.reading.id));
        }
        let refs: Vec<&SensorReading> = entries.iter().map(|e| &e.reading).collect();
        let mut parts = Parts::find(&refs, &devices, &chosen, &cards);
        parts.place_cards(|b, d, f| crate::gpu_slots::place(b, d, f, demo));
        Self {
            entries,
            parts,
            from,
            rates,
        }
    }

    /// Each part as `GET /api/sensors` lists it: its groups, key figures and power.
    pub fn parts_json(&self) -> Vec<Value> {
        let mut by_part: HashMap<&str, Vec<&SensorReading>> = HashMap::new();
        for e in &self.entries {
            if let Some((p, _)) = self.parts.of(&e.reading.id) {
                by_part.entry(p.key.as_str()).or_default().push(&e.reading);
            }
        }
        self.parts
            .parts
            .iter()
            .map(|p| {
                let list = by_part.get(p.key.as_str()).cloned().unwrap_or_default();
                let power =
                    (p.kind == PartKind::GraphicsCard)
                        .then(|| {
                            power(list.iter().map(|r| {
                                (*r, self.parts.of(&r.id).map_or("Other", |(_, g)| g.source))
                            }))
                        })
                        .flatten();
                let figures = figures(p.kind, &list, &self.from, power.as_ref());
                let groups: Vec<&Group> = p
                    .groups
                    .iter()
                    .filter_map(|g| self.parts.groups.iter().find(|x| x.key == *g))
                    .collect();
                let mut v = json!({
                    "key": p.key, "name": p.name, "kind": p.kind, "sources": p.sources,
                    "groups": groups, "figures": figures, "readings": list.len(),
                });
                if p.integrated {
                    v["integrated"] = json!(true);
                }
                if p.unplaced {
                    v["unplaced"] = json!(true);
                }
                if let Some(pci) = &p.pci {
                    v["pci"] = json!(pci);
                    v["place"] = json!(p.place());
                    v["title"] = json!(self.parts.title(p));
                }
                if let Some(slot) = &p.slot {
                    v["slot"] = json!(slot);
                }
                if let Some(auto) = &p.auto_name {
                    v["auto_name"] = json!(auto);
                }
                if let Some(pw) = power {
                    v["power"] = json!(pw);
                }
                v
            })
            .collect()
    }
}

/// The part a history name's values belong to, and the readings it comes from:
/// a sensor's own, a friendly signal's (`cpu.temp`; none when its readings are of
/// several parts: all drives together), a fan channel's device.
pub fn of_history_name<'a>(view: &'a View, name: &str) -> (Option<&'a Part>, Vec<String>) {
    if let Some(id) = name.strip_prefix("sensor:") {
        return (view.parts.of(id).map(|(p, _)| p), vec![id.to_string()]);
    }
    if let Some(rest) = name.strip_prefix(crate::history::FAN) {
        let device = rest.rsplit_once('/').map_or(rest, |(d, _)| d);
        let part = view.parts.part(&format!("dev:{device}")).or_else(|| {
            view.parts
                .groups
                .iter()
                .find(|g| g.key == device)
                .and_then(|g| view.parts.part(&g.part))
        });
        return (part, Vec::new());
    }
    let ids = view.from.get(name).cloned().unwrap_or_default();
    let part_of = |id: &String| view.parts.of(id).map(|(p, _)| p);
    let part = ids.first().and_then(part_of).filter(|p| ids.iter().all(|id| part_of(id).is_some_and(|q| q.key == p.key)));
    (part, ids)
}

#[cfg(test)]
mod tests;

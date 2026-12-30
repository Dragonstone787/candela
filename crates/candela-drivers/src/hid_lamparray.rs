//! Any maker's keyboards, mice and lights that speak HID LampArray, the standard
//! behind Windows' Dynamic Lighting (HID Usage Tables §26, the Lighting and
//! Illumination page 0x59, from HUTRR84).
//!
//! # Protocol
//!
//! Written from the HID Usage Tables and HUTRR84; no code copied. A LampArray is
//! an application collection of six reports. Their report ids and layouts differ
//! between devices (ids 1–6; 2–7 behind a keyboard's report 1; 0x81–0x86 on Acer
//! laptops), so they are read from the report descriptor every time
//! ([`descriptor`]), and each report is known by the usages it holds:
//!
//! | Report | Usages | Used for |
//! |---|---|---|
//! | LampArrayAttributes (get) | LampCount, BoundingBox width, height, depth (µm), LampArrayKind, MinUpdateInterval (µs) | how many lamps, how often |
//! | LampAttributesRequest (set) | LampId | which lamp to describe next |
//! | LampAttributesResponse (get) | LampId, Position X Y Z (µm), UpdateLatency, LampPurposes, Red Green Blue Intensity LevelCount, IsProgrammable, InputBinding | each lamp |
//! | LampMultiUpdate (set) | LampCount, LampUpdateFlags, LampId × n, Red Green Blue Intensity × n | up to n lamps at once |
//! | LampRangeUpdate (set) | LampUpdateFlags, LampIdStart, LampIdEnd, Red Green Blue Intensity | one colour for a range of lamps |
//! | LampArrayControl (set) | AutonomousMode | whether the device runs its own lighting |
//!
//! All are feature reports, except that the two updates may be output reports.
//!
//! - Opening reads the attributes, then each lamp: a request with its id, then the
//!   response, whose id is checked. (A device counts the id up by itself after
//!   each response; some stop at the last lamp instead of wrapping, so every lamp
//!   is asked for.)
//! - `start` turns AutonomousMode off, which pauses the device's own effect, and
//!   waits MinUpdateInterval before the first update; `stop` turns it back on,
//!   which hands the lamps back to the device.
//! - A frame sends the lamps that changed, in LampMultiUpdate reports with
//!   LampUpdateComplete on the last one (a device may hold updates until then),
//!   and frames are at least MinUpdateInterval apart. One colour on every lamp is
//!   one LampRangeUpdate.
//! - Each lamp has its own number of levels per channel (0: no such channel, 1:
//!   on and off only), and a value above it makes the device drop the whole
//!   report, so 0–255 is scaled to each lamp's levels. Intensity stays at its top
//!   level (full gain). A lamp of a fixed colour takes only an intensity.
//! - The device keeps the lamps as last set. Candela sends AutonomousMode off and
//!   every lamp again every few seconds all the same, in case the device was
//!   reset meanwhile.
//! - No GET of the control report: several laptops stall on it.
//!
//! # Layout
//!
//! Lamp positions are in micrometres from the top-left-far corner of the
//! device's bounding box: +X to the right, +Y towards the user, +Z down. The
//! drawing is the view from above, or from the front for an upright device whose
//! lamps spread more in height (Z) than in depth (Y). A keyboard's lamps are named
//! after their keys (InputBinding, a Keyboard page usage), a mouse's after its
//! buttons.

/// Also read by the SteelSeries, Corsair peripherals, Wooting, ASRock and VIA drivers,
/// for their report lengths, and by the Corsair LCD screens' driver and the DeepCool
/// screen driver in `candela-lcd` (another crate, hence public).
pub mod descriptor;

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo, classify};
use candela_core::products::{Drawing, LedSpec, ModelBuilder, PathRole, ZoneSpec, svg};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb,
    ZoneInfo,
};
use descriptor::Kind;
use hidapi::HidApi;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "hid_lamparray";

/// The Lighting and Illumination usage page.
const PAGE: u16 = 0x59;
const LAMP_ARRAY: u16 = 0x01;
const LAMP_COUNT: u16 = 0x03;
const BOUNDING_BOX_WIDTH: u16 = 0x04;
const BOUNDING_BOX_HEIGHT: u16 = 0x05;
const BOUNDING_BOX_DEPTH: u16 = 0x06;
const LAMP_ARRAY_KIND: u16 = 0x07;
const MIN_UPDATE_INTERVAL: u16 = 0x08;
const LAMP_ID: u16 = 0x21;
const POSITION_X: u16 = 0x23;
const POSITION_Y: u16 = 0x24;
const POSITION_Z: u16 = 0x25;
const LAMP_PURPOSES: u16 = 0x26;
const RED_LEVEL_COUNT: u16 = 0x28;
const GREEN_LEVEL_COUNT: u16 = 0x29;
const BLUE_LEVEL_COUNT: u16 = 0x2A;
const INTENSITY_LEVEL_COUNT: u16 = 0x2B;
const IS_PROGRAMMABLE: u16 = 0x2C;
const INPUT_BINDING: u16 = 0x2D;
const RED_UPDATE: u16 = 0x51;
const GREEN_UPDATE: u16 = 0x52;
const BLUE_UPDATE: u16 = 0x53;
const INTENSITY_UPDATE: u16 = 0x54;
const LAMP_UPDATE_FLAGS: u16 = 0x55;
const LAMP_ID_START: u16 = 0x61;
const LAMP_ID_END: u16 = 0x62;
const AUTONOMOUS_MODE: u16 = 0x71;

/// LampUpdateFlags: the last update of a batch.
const UPDATE_COMPLETE: i64 = 0x01;
/// The update channels and the level counts that go with them, red, green, blue
/// and intensity.
const CHANNELS: [u16; 4] = [RED_UPDATE, GREEN_UPDATE, BLUE_UPDATE, INTENSITY_UPDATE];
const LEVEL_COUNTS: [u16; 4] = [
    RED_LEVEL_COUNT,
    GREEN_LEVEL_COUNT,
    BLUE_LEVEL_COUNT,
    INTENSITY_LEVEL_COUNT,
];

/// LampArrayKind values.
const KIND_KEYBOARD: u32 = 0x01;
const KIND_MOUSE: u32 = 0x02;
const KIND_GAME_CONTROLLER: u32 = 0x03;
const KIND_HEADSET: u32 = 0x0B;

/// LampPurposes flags.
const PURPOSE_ACCENT: u32 = 0x02;
const PURPOSE_BRANDING: u32 = 0x04;
const PURPOSE_STATUS: u32 = 0x08;

/// The most lamps Candela reads (LampCount goes to 65535).
const MAX_LAMPS: i64 = 1024;
/// The longest MinUpdateInterval taken from a device.
const MAX_INTERVAL: Duration = Duration::from_secs(1);
/// The longest a frame waits for MinUpdateInterval to pass.
const MAX_WAIT: Duration = Duration::from_millis(250);
const MAX_FPS: f32 = 60.0;
/// Roughly what one report costs on the bus, for the frame rate of big arrays.
const REPORT_TIME: Duration = Duration::from_millis(2);
/// How often AutonomousMode off and every lamp go out again.
const REFRESH: Duration = Duration::from_secs(4);
/// Asks the service for a frame (or [`Device::keepalive`]) at least every 5 s
/// (half of this), for [`REFRESH`] while nothing changes.
const KEEPALIVE: Duration = Duration::from_secs(10);
/// The report descriptor's largest size (Linux's HID_MAX_DESCRIPTOR_SIZE).
const DESCRIPTOR_MAX: usize = 4096;
/// The most values one report of the array may hold: the largest real one, a
/// multi update, has five per lamp slot, a few dozen in all. A descriptor is the
/// device's own word, and a few bytes of it can claim tens of thousands.
const MAX_REPORT_VALUES: usize = 1024;

const WINDOWS_NOTE: &str = "Windows' Dynamic Lighting can set this device's colours too. If \
    Windows and Candela take turns, turn off \"Use Dynamic Lighting on my devices\" in \
    Settings, Personalization, Dynamic Lighting. The lights can flicker while Dynamic Lighting \
    or another program drives this device too; turning Dynamic Lighting off for this device \
    ends it.";

/// Devices handled by this driver: a LampArray collection on any maker's device.
/// A device whose USB ids another driver or a device rule claims is left to it
/// ([`crate::claimed`]).
pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "Any maker",
    name: "HID LampArray device (Dynamic Lighting)",
    vid: crate::ANY_VENDOR,
    pid: None,
    interface: None,
    usage_page: Some(PAGE),
    usage: Some(LAMP_ARRAY),
    collection: None,
    experimental: true,
}];

/// Where one value sits in a report, after the report id.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Value {
    usage: u16,
    offset: u32,
    size: u32,
    min: i64,
    max: i64,
}

/// One of the LampArray's reports: its id, how it goes, its length after the id,
/// and its values on the lighting page, in order.
#[derive(Clone, Debug, PartialEq)]
struct Report {
    id: u8,
    kind: Kind,
    len: usize,
    values: Vec<Value>,
}

impl Report {
    /// The `n`th value of `usage`.
    fn nth(&self, usage: u16, n: usize) -> Option<&Value> {
        self.values.iter().filter(|v| v.usage == usage).nth(n)
    }

    fn has(&self, usage: u16) -> bool {
        self.nth(usage, 0).is_some()
    }

    fn count(&self, usage: u16) -> usize {
        self.values.iter().filter(|v| v.usage == usage).count()
    }

    /// The report to send: its id, then zeros.
    fn blank(&self) -> Vec<u8> {
        let mut buf = vec![0; self.len + 1];
        buf[0] = self.id;
        buf
    }

    /// Sets the `n`th value of `usage` in `buf` (from [`Report::blank`]), kept in
    /// its logical range.
    fn set(&self, buf: &mut [u8], usage: u16, n: usize, value: i64) {
        if let Some(v) = self.nth(usage, n) {
            let value = if v.max > v.min {
                value.clamp(v.min, v.max)
            } else {
                value
            };
            descriptor::put(&mut buf[1..], v.offset, v.size, value as u64);
        }
    }

    /// The first value of `usage` in `buf`, a report read from the device.
    fn read(&self, buf: &[u8], usage: u16) -> Option<i64> {
        let v = self.nth(usage, 0)?;
        descriptor::get(buf.get(1..)?, v.offset, v.size, v.min < 0)
    }
}

/// The LampArray's reports, as its report descriptor lays them out.
#[derive(Clone, Debug, PartialEq)]
struct Reports {
    attributes: Report,
    request: Report,
    response: Report,
    multi: Report,
    range: Option<Report>,
    control: Option<Report>,
    /// Lamps one LampMultiUpdate carries.
    slots: usize,
    /// The longest feature report after its id: what a feature read's buffer holds.
    feature_len: usize,
    /// LampArray collections after the first one, which are left alone.
    more: usize,
}

/// Finds the first LampArray in a report descriptor and its six reports.
fn reports(desc: &[u8]) -> Result<Reports, String> {
    let fields = descriptor::parse(desc).map_err(|e| format!("its report descriptor: {e}"))?;
    let lamp_array = (u32::from(PAGE) << 16) | u32::from(LAMP_ARRAY);
    let mut arrays: Vec<u32> = Vec::new();
    for f in &fields {
        if let Some(top) = f.collections.first()
            && top.kind == descriptor::APPLICATION
            && top.usage == lamp_array
            && !arrays.contains(&top.index)
        {
            arrays.push(top.index);
        }
    }
    let Some(&first) = arrays.first() else {
        return Err("no LampArray (HID usage page 0x59) in its report descriptor".into());
    };
    // Every report's length, from all of its items.
    let mut lengths: HashMap<(Kind, u8), u32> = HashMap::new();
    for f in &fields {
        let end = lengths.entry((f.kind, f.report)).or_default();
        *end = (*end).max(f.end());
    }
    let feature_len = lengths
        .iter()
        .filter(|((kind, _), _)| *kind == Kind::Feature)
        .map(|(_, bits)| bits.div_ceil(8) as usize)
        .max()
        .unwrap_or(0);
    // The array's reports in descriptor order, with their values on the page.
    let mut found: Vec<Report> = Vec::new();
    let inside = |f: &&descriptor::Field| {
        f.variable
            && f.kind != Kind::Input
            && f.collections.first().is_some_and(|c| c.index == first)
    };
    for f in fields.iter().filter(inside) {
        let at = match found
            .iter()
            .position(|r| (r.kind, r.id) == (f.kind, f.report))
        {
            Some(at) => at,
            None => {
                found.push(Report {
                    id: f.report,
                    kind: f.kind,
                    len: lengths[&(f.kind, f.report)].div_ceil(8) as usize,
                    values: Vec::new(),
                });
                found.len() - 1
            }
        };
        for i in 0..f.count {
            let Some(usage) = f.usage(i).filter(|u| u >> 16 == u32::from(PAGE)) else {
                continue;
            };
            if f.size == 0 || found[at].values.len() >= MAX_REPORT_VALUES {
                return Err(format!(
                    "its report descriptor gives report {} more than {MAX_REPORT_VALUES} values, or values without bits",
                    f.report
                ));
            }
            found[at].values.push(Value {
                usage: usage as u16,
                offset: f.offset + i * f.size,
                size: f.size,
                min: f.logical_min,
                max: f.logical_max,
            });
        }
    }
    // Each report is known by a usage only it holds.
    let (mut attributes, mut request, mut response) = (None, None, None);
    let (mut multi, mut range, mut control) = (None, None, None);
    for r in found {
        let slot = if r.has(BOUNDING_BOX_WIDTH) || r.has(MIN_UPDATE_INTERVAL) {
            &mut attributes
        } else if r.has(POSITION_X) || r.has(RED_LEVEL_COUNT) {
            &mut response
        } else if r.has(LAMP_ID_START) {
            &mut range
        } else if r.has(RED_UPDATE) {
            &mut multi
        } else if r.has(AUTONOMOUS_MODE) {
            &mut control
        } else if r.has(LAMP_ID) {
            &mut request
        } else {
            continue;
        };
        if slot.is_none() {
            *slot = Some(r);
        }
    }
    let need = |r: Option<Report>, what: &str, usages: &[u16]| -> Result<Report, String> {
        let r = r.ok_or_else(|| format!("its LampArray has no {what} report"))?;
        match usages.iter().find(|&&u| !r.has(u)) {
            Some(u) => Err(format!("its {what} report has no usage 0x{u:02x}")),
            None => Ok(r),
        }
    };
    let with_channels = |first: &[u16]| [first, &CHANNELS[..]].concat();
    let attributes = need(attributes, "LampArrayAttributes", &[LAMP_COUNT])?;
    let request = need(request, "LampAttributesRequest", &[LAMP_ID])?;
    let response = need(
        response,
        "LampAttributesResponse",
        &[[LAMP_ID].as_slice(), &LEVEL_COUNTS].concat(),
    )?;
    let multi = need(
        multi,
        "LampMultiUpdate",
        &with_channels(&[LAMP_COUNT, LAMP_UPDATE_FLAGS, LAMP_ID]),
    )?;
    let range = match range {
        Some(r) => Some(need(
            Some(r),
            "LampRangeUpdate",
            &with_channels(&[LAMP_ID_START, LAMP_ID_END]),
        )?),
        None => None,
    };
    let control = match control {
        Some(r) => Some(need(Some(r), "LampArrayControl", &[AUTONOMOUS_MODE])?),
        None => None,
    };
    for (r, what) in [
        (&attributes, "LampArrayAttributes"),
        (&request, "LampAttributesRequest"),
        (&response, "LampAttributesResponse"),
    ]
    .into_iter()
    .chain(control.iter().map(|r| (r, "LampArrayControl")))
    {
        if r.kind != Kind::Feature {
            return Err(format!("its {what} report isn't a feature report"));
        }
    }
    let all = [&attributes, &request, &response, &multi]
        .into_iter()
        .chain(range.iter())
        .chain(control.iter());
    for r in all {
        if let Some(v) = r.values.iter().find(|v| v.size == 0 || v.size > 32) {
            return Err(format!(
                "report {} holds a {}-bit value, which Candela doesn't read",
                r.id, v.size
            ));
        }
    }
    // One slot is a lamp id and its four channels; LampCount's maximum is how many
    // slots the device looks at.
    let mut slots = [
        LAMP_ID,
        RED_UPDATE,
        GREEN_UPDATE,
        BLUE_UPDATE,
        INTENSITY_UPDATE,
    ]
    .iter()
    .map(|&u| multi.count(u))
    .min()
    .unwrap_or(0);
    if let Some(v) = multi.nth(LAMP_COUNT, 0).filter(|v| v.max > 0) {
        slots = slots.min(v.max as usize);
    }
    if slots == 0 {
        return Err("its LampMultiUpdate report carries no lamps".into());
    }
    Ok(Reports {
        attributes,
        request,
        response,
        multi,
        range,
        control,
        slots,
        feature_len,
        more: arrays.len() - 1,
    })
}

/// The array, as its LampArrayAttributes report describes it.
#[derive(Clone, Debug, PartialEq)]
struct Attributes {
    lamps: usize,
    /// Width (X), height (Y) and depth (Z) in micrometres.
    size: [i64; 3],
    kind: u32,
    min_interval: Duration,
}

/// One lamp, as its LampAttributesResponse describes it.
#[derive(Clone, Debug, PartialEq)]
struct Lamp {
    id: u16,
    /// X, Y and Z in micrometres.
    position: [i64; 3],
    purposes: u32,
    /// Levels above off of red, green, blue and intensity (0: no such channel).
    levels: [u32; 4],
    programmable: bool,
    /// A Keyboard page usage for a key, a button for a mouse; 0 for none.
    binding: u32,
}

impl Lamp {
    /// It takes a colour (else only a brightness).
    fn coloured(&self) -> bool {
        self.programmable && self.levels[..3].iter().any(|&l| l > 0)
    }
}

/// `v` (0–255) on a channel with `levels` levels above off.
fn level(v: u8, levels: u32) -> u32 {
    (u32::from(v) * levels + 127) / 255
}

/// What a lamp is sent for colour `c`: red, green, blue and intensity.
fn target(lamp: &Lamp, c: Rgb) -> [u32; 4] {
    let [r, g, b, i] = lamp.levels;
    if lamp.coloured() {
        [level(c.r, r), level(c.g, g), level(c.b, b), i]
    } else {
        // A fixed colour, or white: only its brightness, from the brightest channel.
        [0, 0, 0, level(c.r.max(c.g).max(c.b), i)]
    }
}

/// Reads feature report `report`.
fn get_feature<I: HidIo>(io: &mut I, reports: &Reports, report: &Report) -> DeviceResult<Vec<u8>> {
    let mut buf = vec![0u8; reports.feature_len.max(report.len) + 1];
    buf[0] = report.id;
    let n = io.get_feature_report(&mut buf).map_err(classify)?;
    if n < report.len + 1 || buf[0] != report.id {
        return Err(DeviceError::Protocol(format!(
            "asked for report {}, got {n} bytes of report {}",
            report.id, buf[0]
        )));
    }
    buf.truncate(report.len + 1);
    Ok(buf)
}

/// Sends `buf`, a report made from `report`, as the kind of report it is.
fn send<I: HidIo>(io: &mut I, report: &Report, buf: &[u8]) -> DeviceResult<()> {
    match report.kind {
        Kind::Output => io.write(buf).map(drop),
        _ => io.send_feature_report(buf),
    }
    .map_err(classify)
}

fn read_attributes<I: HidIo>(io: &mut I, reports: &Reports) -> DeviceResult<Attributes> {
    let r = &reports.attributes;
    let buf = get_feature(io, reports, r)?;
    let value = |usage| r.read(&buf, usage).unwrap_or(0);
    let lamps = value(LAMP_COUNT);
    if !(1..=MAX_LAMPS).contains(&lamps) {
        return Err(DeviceError::Protocol(format!(
            "it says it has {lamps} lamps; Candela drives 1 to {MAX_LAMPS}"
        )));
    }
    let interval = Duration::from_micros(value(MIN_UPDATE_INTERVAL).max(0) as u64);
    Ok(Attributes {
        lamps: lamps as usize,
        size: [
            value(BOUNDING_BOX_WIDTH),
            value(BOUNDING_BOX_HEIGHT),
            value(BOUNDING_BOX_DEPTH),
        ],
        kind: value(LAMP_ARRAY_KIND) as u32,
        min_interval: interval.min(MAX_INTERVAL),
    })
}

fn lamp_from(r: &Report, buf: &[u8]) -> Option<Lamp> {
    let v = |usage| r.read(buf, usage);
    Some(Lamp {
        id: u16::try_from(v(LAMP_ID)?).ok()?,
        position: [POSITION_X, POSITION_Y, POSITION_Z].map(|u| v(u).unwrap_or(0).max(0)),
        purposes: v(LAMP_PURPOSES).unwrap_or(0) as u32,
        levels: LEVEL_COUNTS.map(|u| v(u).unwrap_or(0).clamp(0, 0xFFFF) as u32),
        programmable: v(IS_PROGRAMMABLE).is_none_or(|p| p != 0),
        binding: v(INPUT_BINDING).unwrap_or(0).clamp(0, 0xFFFF) as u32,
    })
}

/// Reads every lamp: asks for each one, and takes the lamp the device describes,
/// so a device that counts on by itself instead also works.
fn read_lamps<I: HidIo>(io: &mut I, reports: &Reports, count: usize) -> DeviceResult<Vec<Lamp>> {
    let mut lamps: Vec<Option<Lamp>> = vec![None; count];
    for want in 0..count {
        for _ in 0..2 {
            if lamps[want].is_some() {
                break;
            }
            let mut ask = reports.request.blank();
            reports.request.set(&mut ask, LAMP_ID, 0, want as i64);
            send(io, &reports.request, &ask)?;
            let buf = get_feature(io, reports, &reports.response)?;
            if let Some(lamp) = lamp_from(&reports.response, &buf)
                && let Some(spot) = lamps.get_mut(usize::from(lamp.id))
                && spot.is_none()
            {
                *spot = Some(lamp);
            }
        }
    }
    lamps
        .into_iter()
        .enumerate()
        .map(|(i, l)| {
            l.ok_or_else(|| DeviceError::Protocol(format!("it never described lamp {i}")))
        })
        .collect()
}

/// The key a keyboard lamp lights, by its InputBinding (a Keyboard/Keypad page
/// usage), as Candela's keyboard drawings name keys. The SteelSeries driver names its
/// keys with it too.
pub(crate) fn key_name(usage: u32) -> Option<String> {
    let name = match usage {
        0x04..=0x1D => return char::from_u32(u32::from('A') + usage - 0x04).map(String::from),
        0x1E..=0x26 => return Some((usage - 0x1D).to_string()),
        0x27 => "0",
        0x28 => "Enter",
        0x29 => "Esc",
        0x2A => "Backspace",
        0x2B => "Tab",
        0x2C => "Space",
        0x2D => "-",
        0x2E => "=",
        0x2F => "[",
        0x30 => "]",
        0x31 => "\\",
        0x32 => "#",
        0x33 => ";",
        0x34 => "'",
        0x35 => "`",
        0x36 => ",",
        0x37 => ".",
        0x38 => "/",
        0x39 => "Caps Lock",
        0x3A..=0x45 => return Some(format!("F{}", usage - 0x39)),
        0x46 => "Print",
        0x47 => "Scroll Lock",
        0x48 => "Pause",
        0x49 => "Ins",
        0x4A => "Home",
        0x4B => "PgUp",
        0x4C => "Del",
        0x4D => "End",
        0x4E => "PgDn",
        0x4F => "Right",
        0x50 => "Left",
        0x51 => "Down",
        0x52 => "Up",
        0x53 => "NumLock",
        0x54 => "KP /",
        0x55 => "KP *",
        0x56 => "KP -",
        0x57 => "KP +",
        0x58 => "KP Enter",
        0x59..=0x61 => return Some(format!("KP {}", usage - 0x58)),
        0x62 => "KP 0",
        0x63 => "KP .",
        0x64 => "\\ (ISO)",
        0x65 => "Menu",
        0x67 => "KP =",
        0x68..=0x73 => return Some(format!("F{}", usage - 0x68 + 13)),
        0x7F => "Mute",
        0x80 => "Volume Up",
        0x81 => "Volume Down",
        0xE0 => "Left Ctrl",
        0xE1 => "Left Shift",
        0xE2 => "Left Alt",
        0xE3 => "Left Win",
        0xE4 => "Right Ctrl",
        0xE5 => "Right Shift",
        0xE6 => "Right Alt",
        0xE7 => "Right Win",
        _ => return None,
    };
    Some(name.to_string())
}

/// Each lamp's name: its key or button where it has one, else what it is for
/// ("Logo 1", "Lamp 3"). Two lamps of one key are "Space" and "Space 2".
fn lamp_names(kind: u32, lamps: &[Lamp]) -> Vec<String> {
    let mut words: HashMap<&str, usize> = HashMap::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    lamps
        .iter()
        .map(|l| {
            let bound = match (kind, l.binding) {
                (_, 0) => None,
                (KIND_KEYBOARD, key) => key_name(key),
                (KIND_MOUSE, 1) => Some("Left button".to_string()),
                (KIND_MOUSE, 2) => Some("Right button".to_string()),
                (KIND_MOUSE, 3) => Some("Middle button".to_string()),
                (KIND_MOUSE, b) => Some(format!("Button {b}")),
                _ => None,
            };
            let name = bound.unwrap_or_else(|| {
                let word = if l.purposes & PURPOSE_BRANDING != 0 {
                    "Logo"
                } else if l.purposes & PURPOSE_STATUS != 0 {
                    "Status light"
                } else if l.purposes & PURPOSE_ACCENT != 0 {
                    "Accent"
                } else {
                    "Lamp"
                };
                let n = words.entry(word).or_default();
                *n += 1;
                format!("{word} {n}")
            });
            let n = seen.entry(name.clone()).or_default();
            *n += 1;
            if *n > 1 { format!("{name} {n}") } else { name }
        })
        .collect()
}

/// The typical distance from a point to its nearest neighbour (the median).
fn pitch(points: &[[f32; 2]]) -> Option<f32> {
    let mut nearest: Vec<f32> = points
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            points
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .map(|(_, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
                .filter(|&d| d > 0.5)
                .min_by(f32::total_cmp)
        })
        .collect();
    nearest.sort_by(f32::total_cmp);
    nearest.get(nearest.len() / 2).copied()
}

/// The zones and drawing: the device's face (from above, or from the front for an
/// upright device) with each lamp where the device says it is.
fn model(name: &str, attributes: &Attributes, lamps: &[Lamp]) -> (Vec<ZoneInfo>, Drawing) {
    let spread = |axis: usize| {
        let (lo, hi) = lamps
            .iter()
            .map(|l| l.position[axis])
            .fold((i64::MAX, i64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        hi.saturating_sub(lo)
    };
    let down = if spread(2) > spread(1) { 2 } else { 1 };
    let mm = |um: i64| um as f32 / 1000.0;
    let mut points: Vec<[f32; 2]> = lamps
        .iter()
        .map(|l| [mm(l.position[0]), mm(l.position[down])])
        .collect();
    if lamps.len() > 1 && spread(0) == 0 && spread(down) == 0 {
        // No positions given: a row.
        for (i, p) in points.iter_mut().enumerate() {
            *p = [10.0 + 12.0 * i as f32, 10.0];
        }
    }
    let far = points
        .iter()
        .fold([0f32; 2], |m, p| [m[0].max(p[0]), m[1].max(p[1])]);
    let w = mm(attributes.size[0]).max(far[0] + 5.0).max(20.0);
    let h = mm(attributes.size[down]).max(far[1] + 5.0).max(20.0);
    let keyboard = attributes.kind == KIND_KEYBOARD;
    let pitch = pitch(&points);
    let mut b = ModelBuilder::generic("generic.lamparray", name, [w, h]);
    b.path(
        PathRole::Body,
        1,
        svg::Path::new()
            .round_rect(0.0, 0.0, w, h, (w.min(h) * 0.08).min(8.0))
            .build(),
    );
    let leds = points
        .iter()
        .map(|&[x, y]| {
            if keyboard {
                let side = pitch.map_or(15.0, |p| (p * 0.85).clamp(5.0, 17.0));
                LedSpec::key(x, y, side, side)
            } else {
                LedSpec::dot(x, y, pitch.map_or(6.0, |p| (p * 0.6).clamp(3.0, 12.0)))
            }
        })
        .collect();
    let names = lamp_names(attributes.kind, lamps);
    b.zone(ZoneSpec::new("Lamps", [0.0, 0.0, w, h], leds).names(names));
    let m = b.build();
    (m.zones, m.drawing)
}

fn device_kind(kind: u32) -> DeviceKind {
    match kind {
        KIND_KEYBOARD => DeviceKind::Keyboard,
        KIND_MOUSE => DeviceKind::Mouse,
        KIND_GAME_CONTROLLER => DeviceKind::Controller,
        KIND_HEADSET => DeviceKind::Headset,
        _ => DeviceKind::Other,
    }
}

/// Facts about the opened interface, gathered by [`open`].
struct Meta {
    id: String,
    vendor: String,
    name: String,
    location: String,
    serial: Option<String>,
}

/// A device with a LampArray.
pub struct LampArray<I: HidIo> {
    io: I,
    info: DeviceInfo,
    reports: Reports,
    attributes: Attributes,
    lamps: Vec<Lamp>,
    zones: Vec<ZoneInfo>,
    drawing: Drawing,
    /// What each lamp was sent last (red, green, blue, intensity); `None`: unknown.
    sent: Vec<Option<[u32; 4]>>,
    /// The last frame, sent again on a keepalive.
    last: Vec<Rgb>,
    /// When the last update went out, for MinUpdateInterval.
    updated: Option<Instant>,
    /// When AutonomousMode off and every lamp last went out.
    refreshed: Instant,
    /// AutonomousMode is off: Candela has the lamps.
    running: bool,
}

impl<I: HidIo> LampArray<I> {
    /// Reads the LampArray's reports from `desc`, then its attributes and lamps.
    fn new(mut io: I, desc: &[u8], meta: Meta) -> Result<Self, String> {
        let reports = reports(desc)?;
        let attributes = read_attributes(&mut io, &reports)
            .map_err(|e| format!("reading its LampArray: {e}"))?;
        let mut lamps = read_lamps(&mut io, &reports, attributes.lamps)
            .map_err(|e| format!("reading its lamps: {e}"))?;
        // No more levels than the update reports can carry.
        for l in &mut lamps {
            for (level, channel) in l.levels.iter_mut().zip(CHANNELS) {
                if let Some(v) = reports.multi.nth(channel, 0).filter(|v| v.max > 0) {
                    *level = (*level).min(v.max as u32);
                }
            }
        }
        let (zones, drawing) = model(&meta.name, &attributes, &lamps);
        Ok(Self {
            io,
            info: DeviceInfo {
                id: meta.id,
                name: meta.name,
                vendor: meta.vendor,
                kind: device_kind(attributes.kind),
                driver: DRIVER.into(),
                location: meta.location,
                serial: meta.serial,
                firmware: None,
                product: None,
            },
            sent: vec![None; lamps.len()],
            last: Vec::new(),
            reports,
            attributes,
            lamps,
            zones,
            drawing,
            updated: None,
            refreshed: Instant::now(),
            running: false,
        })
    }

    /// Turns AutonomousMode on (the device's own lighting) or off (Candela's).
    fn set_autonomous(&mut self, on: bool) -> DeviceResult<()> {
        let Some(r) = &self.reports.control else {
            return Ok(());
        };
        let mut buf = r.blank();
        r.set(&mut buf, AUTONOMOUS_MODE, 0, i64::from(on));
        send(&mut self.io, r, &buf)
    }

    /// Takes the lamps again: AutonomousMode off, and every lamp sent with the
    /// next frame.
    fn take_back(&mut self) -> DeviceResult<()> {
        self.set_autonomous(false)?;
        self.sent.fill(None);
        self.refreshed = Instant::now();
        Ok(())
    }

    /// Sends lamps `changed` (indexes) as `targets` has them, in LampMultiUpdate
    /// reports, LampUpdateComplete on the last.
    fn send_multi(&mut self, changed: &[usize], targets: &[[u32; 4]]) -> DeviceResult<()> {
        let r = &self.reports.multi;
        let batches = changed.len().div_ceil(self.reports.slots);
        for (k, batch) in changed.chunks(self.reports.slots).enumerate() {
            let mut buf = r.blank();
            r.set(&mut buf, LAMP_COUNT, 0, batch.len() as i64);
            let last = k + 1 == batches;
            r.set(
                &mut buf,
                LAMP_UPDATE_FLAGS,
                0,
                if last { UPDATE_COMPLETE } else { 0 },
            );
            for (slot, &i) in batch.iter().enumerate() {
                r.set(&mut buf, LAMP_ID, slot, i64::from(self.lamps[i].id));
                for (channel, value) in CHANNELS.iter().zip(targets[i]) {
                    r.set(&mut buf, *channel, slot, i64::from(value));
                }
            }
            send(&mut self.io, r, &buf)?;
            for &i in batch {
                self.sent[i] = Some(targets[i]);
            }
        }
        Ok(())
    }

    /// Sends one value to every lamp in a LampRangeUpdate.
    fn send_range(&mut self, r: &Report, value: [u32; 4]) -> DeviceResult<()> {
        let mut buf = r.blank();
        r.set(&mut buf, LAMP_UPDATE_FLAGS, 0, UPDATE_COMPLETE);
        r.set(&mut buf, LAMP_ID_START, 0, 0);
        r.set(&mut buf, LAMP_ID_END, 0, self.lamps.len() as i64 - 1);
        for (channel, v) in CHANNELS.iter().zip(value) {
            r.set(&mut buf, *channel, 0, i64::from(v));
        }
        send(&mut self.io, r, &buf)?;
        self.sent.fill(Some(value));
        Ok(())
    }
}

impl<I: HidIo> Device for LampArray<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        Some(self.drawing.clone())
    }

    fn capabilities(&self) -> Capabilities {
        let interval = self.attributes.min_interval.as_secs_f32();
        let mut fps = if interval > 0.0 {
            1.0 / interval
        } else {
            MAX_FPS
        };
        // A frame of every lamp should take at most half the frame time on the bus.
        let reports = self.lamps.len().div_ceil(self.reports.slots) as f32;
        fps = fps.min(0.5 / (REPORT_TIME.as_secs_f32() * reports));
        let mut caps = Capabilities::live(fps.clamp(1.0, MAX_FPS))
            .with_keepalive(KEEPALIVE)
            .with_note(
                "Driven through HID LampArray, the standard behind Windows' Dynamic Lighting. \
                 Its own lighting comes back when Candela stops.",
            );
        if self.reports.control.is_none() {
            caps = caps.with_note(
                "It has no lighting of its own to go back to: it keeps Candela's last colours \
                 when Candela stops.",
            );
        }
        let fixed = self.lamps.iter().filter(|l| !l.coloured()).count();
        if fixed > 0 {
            caps = caps.with_note(format!(
                "{fixed} of its {} lamps have a colour of their own: Candela sets only how \
                 bright they are.",
                self.lamps.len()
            ));
        }
        let coarse = self
            .lamps
            .iter()
            .any(|l| l.coloured() && l.levels[..3].iter().any(|&n| (1..16).contains(&n)));
        if coarse {
            caps = caps.with_note(
                "Some lamps have only a few levels per colour (on and off, for some): colours \
                 are rounded to them.",
            );
        }
        if self.reports.more > 0 {
            caps = caps.with_note(format!(
                "It has {} more LampArray{} on this connection, which Candela leaves alone.",
                self.reports.more,
                if self.reports.more == 1 { "" } else { "s" }
            ));
        }
        if cfg!(windows) {
            caps = caps.with_note(WINDOWS_NOTE);
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.take_back()?;
        self.running = true;
        // The device pauses its own effect; the first update waits MinUpdateInterval.
        std::thread::sleep(self.attributes.min_interval.min(MAX_WAIT));
        self.updated = None;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.lamps.len() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {}",
                colors.len(),
                self.lamps.len()
            )));
        }
        if self.refreshed.elapsed() >= REFRESH {
            self.take_back()?;
        }
        self.last.clear();
        self.last.extend_from_slice(colors);
        let targets: Vec<[u32; 4]> = self
            .lamps
            .iter()
            .zip(colors)
            .map(|(l, &c)| target(l, c))
            .collect();
        let changed: Vec<usize> = (0..targets.len())
            .filter(|&i| self.sent[i] != Some(targets[i]))
            .collect();
        if changed.is_empty() {
            return Ok(());
        }
        if let Some(at) = self.updated {
            let wait = self.attributes.min_interval.saturating_sub(at.elapsed());
            if !wait.is_zero() {
                std::thread::sleep(wait.min(MAX_WAIT));
            }
        }
        let one_colour = changed.len() == targets.len() && targets.windows(2).all(|w| w[0] == w[1]);
        let result = match self.reports.range.clone() {
            Some(range) if one_colour => self.send_range(&range, targets[0]),
            _ => self.send_multi(&changed, &targets),
        };
        self.updated = Some(Instant::now());
        result
    }

    /// Half a second after the lighting stops changing, every lamp goes out once
    /// more. After that the keepalive sends every lamp again by itself
    /// ([`REFRESH`], [`KEEPALIVE`]).
    fn resend(&self) -> Resend {
        Resend { every: None, ..Resend::DEFAULT }
    }

    fn forget_shown(&mut self) {
        self.sent.fill(None);
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.take_back()?;
        if self.last.len() == self.lamps.len() {
            let last = std::mem::take(&mut self.last);
            return self.write_frame(&last);
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        if !std::mem::take(&mut self.running) {
            return Ok(());
        }
        self.sent.fill(None);
        self.set_autonomous(true)
    }
}

/// Opens one matched HID interface: reads its report descriptor and LampArray.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let (vendor, name) = crate::found_names(entry, info);
    let dev = hid_util::open_device(api, info)?;
    let mut desc = vec![0u8; DESCRIPTOR_MAX];
    let n = dev
        .get_report_descriptor(&mut desc)
        .map_err(|e| format!("{name}: reading its report descriptor: {e}"))?;
    desc.truncate(n);
    let meta = Meta {
        id: hid_util::device_id(DRIVER, info),
        vendor,
        name: name.clone(),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
    };
    LampArray::new(dev, &desc, meta)
        .map(|d| Box::new(d) as Box<dyn Device>)
        .map_err(|e| format!("{name}: {e}"))
}

#[cfg(test)]
mod tests;

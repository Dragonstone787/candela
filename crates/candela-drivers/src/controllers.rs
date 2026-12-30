//! The buttons of joysticks, throttles, gamepads, button boxes and pedals, of any maker:
//! what the USB HID class says of them is enough, so there is no driver for each. The
//! device's report descriptor says which buttons and hats it has and where they are in its
//! reports (HID Usage Tables: Generic Desktop page, joystick 04, gamepad 05, multi-axis
//! controller 08, hat switch 39, D-pad 90 to 93; the Button page 09).
//!
//! - **Only read.** Nothing is ever sent to the device, and it is opened only while someone
//!   wants to hear of its buttons ([`HearsKeys::open`]). Every program with a handle gets
//!   its own copy of the reports, so a game doesn't notice.
//! - **Axes aren't buttons.** A stick's movement, a throttle and a gamepad's triggers are
//!   skipped.
//! - **A switch that is on is no press.** The switches of a throttle are buttons that stay
//!   down. What is down when the device is opened is how it stands, not something the user
//!   just did ([`Hearer::first`]).
//! - **Few wake-ups.** A stick may send a thousand reports a second. They are taken in one
//!   go every few milliseconds; none is lost, as the system keeps them meanwhile.

use crate::hid_lamparray::descriptor::{self, Field, Kind as ReportKind};
use crate::hid_util::{self, HidIo};
use candela_core::heard::{DeviceTag, HeardKey, Hearing, HearsKeys, Way};
use candela_core::{DeviceError, DeviceResult};
use hidapi::HidApi;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

const DESKTOP: u16 = 0x01;
const BUTTON_PAGE: u32 = 0x09;
const HAT: u32 = 0x0001_0039;
/// The D-pad's usages with the way each is.
const PAD: [(u32, Way); 4] = [(0x0001_0090, Way::Up), (0x0001_0091, Way::Down), (0x0001_0092, Way::Right), (0x0001_0093, Way::Left)];
/// The usages of a keyboard and a mouse as a whole.
const TYPES: [u16; 3] = [0x02, 0x06, 0x07];

/// How long a wait for the next report lasts, at most: so often it is looked whether to stop.
const WAIT_MS: i32 = 250;
/// The pause after the reports that waited were taken.
const GAP: Duration = Duration::from_millis(8);
/// More reports than the system keeps for one handle.
const AT_ONCE: usize = 256;

/// What kind of thing it is, as it says itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Stick,
    Gamepad,
    /// A "multi-axis controller": throttles, pedals, button boxes.
    Other,
}

impl Kind {
    fn of(page: u16, usage: u16) -> Option<Kind> {
        match (page, usage) {
            (DESKTOP, 0x04) => Some(Kind::Stick),
            (DESKTOP, 0x05) => Some(Kind::Gamepad),
            (DESKTOP, 0x08) => Some(Kind::Other),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Kind::Stick => "stick",
            Kind::Gamepad => "gamepad",
            Kind::Other => "controller",
        }
    }
}

/// One interface of the system's list of HID devices.
#[derive(Clone, Debug)]
struct Listed {
    vid: u16,
    pid: u16,
    serial: Option<String>,
    product: String,
    page: u16,
    usage: u16,
    path: CString,
    /// The same for every interface of one device ([`hid_util::physical_key`]).
    device: String,
    /// Candela has a driver for it.
    known: bool,
}

/// A game controller that is plugged in.
#[derive(Debug)]
pub struct Controller {
    pub tag: DeviceTag,
    /// As it calls itself.
    pub name: String,
    pub kind: Kind,
    path: CString,
    /// Which of its device's game controllers it is, from 0 on.
    part: usize,
    /// Its buttons, once they were read from it.
    layout: OnceLock<Layout>,
}

/// The game controllers in the system's list, `had` among them as they were: what one of
/// those said of its buttons needn't be asked again. `known`: whether Candela has a driver
/// for a device. A keyboard or mouse of those that is a controller besides, as Keychron's
/// magnetic keyboards are, isn't one here.
pub fn list(api: &HidApi, had: &[Arc<Controller>], known: &dyn Fn(&hidapi::DeviceInfo) -> bool) -> Vec<Arc<Controller>> {
    let listed = api.device_list().map(|info| Listed {
        vid: info.vendor_id(),
        pid: info.product_id(),
        serial: info.serial_number().map(str::to_string),
        product: info.product_string().unwrap_or_default().trim().to_string(),
        page: info.usage_page(),
        usage: info.usage(),
        path: info.path().to_owned(),
        device: hid_util::physical_key(info),
        known: known(info),
    });
    found(&listed.collect::<Vec<_>>(), had)
}

fn found(listed: &[Listed], had: &[Arc<Controller>]) -> Vec<Arc<Controller>> {
    let any = |device: &str, is: &dyn Fn(&Listed) -> bool| listed.iter().any(|l| l.device == device && is(l));
    let types = |device: &str| any(device, &|l| l.known) && any(device, &|l| l.page == DESKTOP && TYPES.contains(&l.usage));
    let mut parts: BTreeMap<&str, Vec<(&Listed, Kind)>> = BTreeMap::new();
    for l in listed {
        if let Some(kind) = Kind::of(l.page, l.usage)
            && !types(&l.device)
        {
            parts.entry(&l.device).or_default().push((l, kind));
        }
    }
    let mut out = Vec::new();
    for mut same in parts.into_values() {
        // The system lists them in any order; their paths number them.
        same.sort_by(|a, b| a.0.path.cmp(&b.0.path));
        for (part, (l, kind)) in same.into_iter().enumerate() {
            let tag = DeviceTag::new(l.vid, l.pid, l.serial.as_deref(), part);
            if let Some(before) = had.iter().find(|c| c.tag == tag && c.path == l.path) {
                out.push(Arc::clone(before));
                continue;
            }
            let name = if l.product.is_empty() { format!("USB {:04X}:{:04X}", l.vid, l.pid) } else { l.product.clone() };
            let name = if part == 0 { name } else { format!("{name} ({})", part + 1) };
            out.push(Arc::new(Controller { tag, name, kind, path: l.path.clone(), part, layout: OnceLock::new() }));
        }
    }
    out
}

impl Controller {
    /// Its buttons and where they are, read from it the first time.
    fn layout(&self) -> DeviceResult<&Layout> {
        if let Some(layout) = self.layout.get() {
            return Ok(layout);
        }
        let api = hid_util::search::list_all().map_err(hid_util::hid_err)?;
        let io = hid_util::open_path(&api, &self.path).map_err(DeviceError::Io)?;
        let desc = crate::read_only::report_descriptor(&io).map_err(DeviceError::Io)?;
        let fields = descriptor::parse(&desc).map_err(|e| DeviceError::Protocol(format!("its report descriptor: {e}")))?;
        Ok(self.layout.get_or_init(|| Layout::of(&fields, self.part)))
    }
}

impl HearsKeys for Controller {
    /// None while it can't be read.
    fn keys(&self) -> &[HeardKey] {
        self.layout().map(|l| l.keys.as_slice()).unwrap_or_default()
    }

    fn open(&self) -> DeviceResult<Box<dyn Hearing + '_>> {
        listen_to(&self.path, self.layout()?)
    }
}

/// Opens the interface at `path` to hear what `reports` finds in its reports.
pub fn listen_to<'a>(path: &CString, reports: &'a dyn Reports) -> DeviceResult<Box<dyn Hearing + 'a>> {
    let api = hid_util::search::list_all().map_err(hid_util::hid_err)?;
    let io = hid_util::open_path(&api, path).map_err(DeviceError::Io)?;
    Ok(Box::new(Open { io, reports }))
}

/// What a report says of one button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// Whether it is down.
    Down(HeardKey, bool),
    /// A dial was turned by so many notches.
    Turned(HeardKey, u8),
}

/// A device's reports, as far as its buttons go.
pub trait Reports: Send + Sync {
    /// Everything `report` says; nothing for a report without buttons.
    fn read(&self, report: &[u8], said: &mut dyn FnMut(Said));

    /// Whether it may report how it stands without anything having been pressed. One that
    /// only reports a change is all up when it is opened.
    fn tells_how_it_stands(&self) -> bool;
}

/// Where a value is in a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    report: u8,
    offset: u32,
    size: u32,
}

impl Place {
    fn of(field: &Field, i: u32) -> Place {
        Place { report: field.report, offset: field.offset + field.size * i, size: field.size }
    }

    /// The value in what follows the report's id; `None` when it is too short for it.
    fn read(self, data: &[u8]) -> Option<u32> {
        let mut value = 0;
        for i in 0..self.size.min(32) {
            let at = self.offset + i;
            let byte = data.get(usize::try_from(at / 8).ok()?)?;
            value |= u32::from(byte >> (at % 8) & 1) << i;
        }
        Some(value)
    }
}

/// A hat: where it is, the number of its first position, and how many it has (4 or 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hat {
    place: Place,
    first: u32,
    positions: u32,
    keys: [HeardKey; 4],
}

impl Hat {
    /// Which ways it is pushed: two at a corner, none in the middle.
    fn ways(&self, value: u32) -> [bool; 4] {
        let mut out = [false; 4];
        let Some(at) = value.checked_sub(self.first).filter(|at| *at < self.positions) else {
            return out;
        };
        // In eighths of a turn from the front, clockwise.
        let eighth = at * 8 / self.positions;
        out[(eighth / 2) as usize] = true;
        out[(eighth.div_ceil(2) % 4) as usize] = true;
        out
    }
}

/// The buttons and hats of a controller.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Layout {
    keys: Vec<HeardKey>,
    buttons: Vec<(HeardKey, Place)>,
    hats: Vec<Hat>,
    /// Its reports begin with their number.
    numbered: bool,
}

impl Layout {
    /// `part`: which of the controllers in the descriptor. Windows gives each as a device
    /// of its own, with a descriptor that has only that one.
    fn of(fields: &[Field], part: usize) -> Layout {
        let top = |f: &Field| f.collections.first().filter(|c| Kind::of((c.usage >> 16) as u16, c.usage as u16).is_some()).map(|c| c.index);
        let tops: BTreeSet<u32> = fields.iter().filter_map(top).collect();
        let Some(mine) = tops.iter().nth(part).or(tops.first()).copied() else {
            return Layout::default();
        };
        let mut out = Layout { numbered: fields.iter().any(|f| f.report != 0), ..Layout::default() };
        let values = fields
            .iter()
            .filter(|f| f.kind == ReportKind::Input && f.variable && top(f) == Some(mine))
            .flat_map(|f| (0..f.count).filter_map(move |i| Some((f, Place::of(f, i), f.usage(i)?))));
        let mut pads = 0;
        for (field, place, usage) in values {
            if usage >> 16 == BUTTON_PAGE {
                if let Some(key) = HeardKey::button(usage & 0xFFFF)
                    && !out.buttons.iter().any(|(k, _)| *k == key)
                {
                    out.buttons.push((key, place));
                }
            } else if usage == HAT {
                let positions = u32::try_from(field.logical_max - field.logical_min + 1).unwrap_or(0);
                let keys = hat_keys(out.hats.len() as u32 + 1);
                if let (4 | 8, Ok(first), Some(keys)) = (positions, u32::try_from(field.logical_min), keys) {
                    out.hats.push(Hat { place, first, positions, keys });
                }
            } else if let Some((_, way)) = PAD.iter().find(|(u, _)| *u == usage)
                && pads < PAD.len()
                && let Some(key) = HeardKey::hat(1, *way)
            {
                pads += 1;
                out.buttons.push((key, place));
            }
        }
        out.buttons.sort_by_key(|(key, _)| *key);
        out.keys = out.buttons.iter().map(|(key, _)| *key).chain(out.hats.iter().flat_map(|h| h.keys)).collect();
        out.keys.sort_unstable();
        out.keys.dedup();
        out
    }
}

/// The four ways of hat `n`.
fn hat_keys(n: u32) -> Option<[HeardKey; 4]> {
    let way = |way| HeardKey::hat(n, way);
    Some([way(Way::Up)?, way(Way::Right)?, way(Way::Down)?, way(Way::Left)?])
}

impl Reports for Layout {
    fn read(&self, report: &[u8], said: &mut dyn FnMut(Said)) {
        let (id, data) = match (self.numbered, report) {
            (true, [id, data @ ..]) => (*id, data),
            (true, []) => return,
            (false, data) => (0, data),
        };
        for (key, place) in self.buttons.iter().filter(|(_, p)| p.report == id) {
            if let Some(value) = place.read(data) {
                said(Said::Down(*key, value != 0));
            }
        }
        for hat in self.hats.iter().filter(|h| h.place.report == id) {
            if let Some(value) = hat.place.read(data) {
                for (key, down) in hat.keys.iter().zip(hat.ways(value)) {
                    said(Said::Down(*key, down));
                }
            }
        }
    }

    fn tells_how_it_stands(&self) -> bool {
        true
    }
}

/// An interface while it is open.
struct Open<'a, I: HidIo> {
    io: I,
    reports: &'a dyn Reports,
}

impl<I: HidIo> Hearing for Open<'_, I> {
    fn listen(&mut self, stop: &AtomicBool, heard: &mut dyn FnMut(HeardKey, bool)) -> DeviceResult<()> {
        let mut hearer = Hearer::new(self.reports);
        let ended = self.take(stop, &mut hearer, heard);
        hearer.release(heard);
        ended
    }
}

impl<I: HidIo> Open<'_, I> {
    fn take(&mut self, stop: &AtomicBool, hearer: &mut Hearer<'_>, heard: &mut dyn FnMut(HeardKey, bool)) -> DeviceResult<()> {
        let mut buf = [0u8; 1025];
        while !stop.load(Ordering::Relaxed) {
            match self.io.read_timeout(&mut buf, WAIT_MS) {
                Ok(n) => hearer.take(&buf[..n], heard),
                Err(DeviceError::Timeout) => continue,
                Err(e) => return Err(e),
            }
            for _ in 0..AT_ONCE {
                match self.io.read_timeout(&mut buf, 0) {
                    Ok(n) => hearer.take(&buf[..n], heard),
                    Err(DeviceError::Timeout) => break,
                    Err(e) => return Err(e),
                }
            }
            std::thread::sleep(GAP);
        }
        Ok(())
    }
}

/// Makes presses and releases of what the reports say.
struct Hearer<'a> {
    reports: &'a dyn Reports,
    down: BTreeSet<HeardKey>,
    /// The buttons a report has spoken of: before, it isn't known how one stands.
    spoken: BTreeSet<HeardKey>,
}

impl<'a> Hearer<'a> {
    fn new(reports: &'a dyn Reports) -> Self {
        Hearer { reports, down: BTreeSet::new(), spoken: BTreeSet::new() }
    }

    fn take(&mut self, report: &[u8], heard: &mut dyn FnMut(HeardKey, bool)) {
        let mut said = Vec::new();
        self.reports.read(report, &mut |s| said.push(s));
        self.first(&said);
        for s in said {
            match s {
                Said::Down(key, true) if self.down.insert(key) => heard(key, true),
                Said::Down(key, false) if self.down.remove(&key) => heard(key, false),
                Said::Down(..) => {}
                Said::Turned(key, notches) => {
                    for _ in 0..notches {
                        heard(key, true);
                        heard(key, false);
                    }
                }
            }
        }
    }

    /// What a report says of buttons no report spoke of before is how they stand, and no
    /// press: a switch that is on when the device is opened, or when it wakes, is no press,
    /// also on a device that reports changes only, where its first report comes later.
    /// That costs the first press on such a device; a hotkey that goes off by itself is
    /// worse.
    fn first(&mut self, said: &[Said]) {
        let news = said.iter().filter_map(|s| match s {
            Said::Down(key, down) if self.spoken.insert(*key) => Some((*key, *down)),
            _ => None,
        });
        let stand: Vec<HeardKey> = news.filter(|(_, down)| *down).map(|(key, _)| key).collect();
        if self.reports.tells_how_it_stands() {
            self.down.extend(stand);
        }
    }

    /// Tells what is down as released.
    fn release(&mut self, heard: &mut dyn FnMut(HeardKey, bool)) {
        for key in std::mem::take(&mut self.down) {
            heard(key, false);
        }
    }
}

#[cfg(test)]
mod tests;

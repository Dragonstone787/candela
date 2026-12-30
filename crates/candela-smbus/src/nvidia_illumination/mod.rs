//! NVIDIA graphics cards' lighting through NVIDIA's own driver: NVAPI's
//! illumination zones, on Windows (`nvapi64.dll`) and Linux
//! (`libnvidia-api.so.1`, from NVIDIA's driver 525 on).
//!
//! **Experimental**, untested on real hardware. Every NVIDIA card whose driver
//! lists illumination zones becomes a device with one LED per zone, whatever its
//! maker: the Founders Edition cards first of all (the RTX 5090's front, top and
//! back lights). Cards whose driver lists none are left alone, and so are the
//! cards Candela already lights through their I²C port (see "Driven once" below).
//!
//! # What goes out
//!
//! Reads, when the card is opened and again each time Candela takes it
//! ([`Device::start`]): `NvAPI_GPU_ClientIllumZonesGetInfo` (whether the card has
//! lighting zones, of which type, where; a card without lighting answers
//! `NVAPI_NOT_SUPPORTED`), `NvAPI_GPU_ClientIllumDevicesGetInfo` (the control
//! modes each lighting device takes) and `NvAPI_GPU_ClientIllumZonesGetControl`
//! for the values the zones show now.
//!
//! The only write is `NvAPI_GPU_ClientIllumZonesSetControl` in [`Card::send`],
//! which checks the table against the allow-list ([`allowed`]) right before the
//! call. A table may go out when it is the card's own table as read, with nothing
//! changed but zones Candela drives, each put in manual mode with nothing but its
//! type's manual values (colour for RGB zones, colour and white for RGBW zones,
//! brightness up to 100 for all four types). The card's own table as read goes out
//! unchanged when Candela stops: the hand-back, which also restores a zone's own
//! effect (piecewise-linear mode) if it had one.
//!
//! Left out of what the sources can send, and why:
//!
//! - **The stored defaults.** `bDefault` set reads or writes "the card's stored
//!   defaults instead of the active set" (felight); writing them would store
//!   values on the card. Candela never sets it, also not to read: only the active
//!   values are read and written. They don't outlast a restart or a sleep (felight
//!   applies its settings again at every boot and resume for that reason).
//! - **Piecewise-linear effects** (the card's own breathing and cycling): Candela
//!   sends colours, not effects; the only piecewise values that go out are the
//!   card's own, handed back unchanged.
//! - **`NvAPI_GPU_ClientIllumDevicesSetControl`** (the lighting devices' sync and
//!   timestamps), not used by felight's tools either, and nothing else of NVAPI
//!   (clocks, fans, displays). The older `NvAPI_GPU_SetIllumination` (logo and SLI
//!   bridge brightness) is left out too: it may reach the same lights.
//! - **Writing back to check** (felight's `--verify` reads every write back): not
//!   needed; a dropped write is sent again with the next change and a second after
//!   the last one ([`Device::resend`]).
//!
//! # Pacing
//!
//! At least 30 ms between two calls to a card's lighting functions, as felight
//! does ("the FE controller has been seen to drop back-to-back writes", after the
//! ~30 ms OpenRGB waits: a timing fact, no code of it), and at most ten writes a
//! second ([`MAX_FPS`]; nvidia_FE_lighting's Windows app waits 100 ms between
//! zone writes). A frame is one write for every zone, sent only when a zone's
//! values change.
//!
//! # Driven once
//!
//! ASUS cards the ENE driver knows ([`crate::ene::find_gpu`]) are reached through
//! their ENE controller on the card's I²C port while that driver is on; their
//! illumination zones are then skipped without a single call. An illumination
//! device of type MCU sits "in the I2C Devices Table" (`nvapi.h`), so the zones
//! may well be the same lights, and nothing shows they aren't. A card whose PCI ids
//! NVAPI doesn't give is skipped too while the ENE driver is on, as it may be one
//! of its. With the ENE driver off, the card's zones are offered like any other
//! card's. The same goes for the cards of the other makers' drivers
//! ([`crate::GpuDriver`]) while theirs is on. Only where a card's PCI ids are ones that
//! many makers' cards carry ([`crate::palit_gpu`]) its zones are offered unless that
//! driver has it: the card's controller then said that it isn't one of its cards.
//!
//! # Sources
//!
//! Ported from nvidia_FE_lighting (<https://github.com/intel00000/nvidia_FE_lighting>,
//! commit fdb3e03692): `linux/src/device.c` (`read_zones`: the reads, their order,
//! the zone count and the mode mask per zone; `set_zone`: the read-modify-write of
//! the whole table in manual mode), `linux/src/nvapi_loader.c` (`nv_pace`, the
//! functions resolved, the library loading in [`crate::nvapi::library`]),
//! `linux/src/model.c` (in [`abi`]), `linux/README.md` and `linux/src/main.c`
//! (what `--default` does), and the Windows app's `NvApiWrapper/NvApiDll.cpp` and
//! `nvidia_FE_lighting/MainWindow.xaml.cs` (the GPU names, the active values only,
//! 100 ms between writes); the test cards in `tests.rs` are its
//! `linux/tests/rigs/fe5090.rig` and `mock3.rig`, and the fake checks what its
//! `linux/tests/mock/nvapi.c` checks. The structures and ids are NVIDIA's (see
//! [`abi`]). nvidia_FE_lighting's licence, whose copyright line is the MIT
//! template's, left unfilled:
//!
//! ```text
//! MIT License
//!
//! Copyright (c) [year] [fullname]
//!
//! Permission is hereby granted, free of charge, to any person obtaining a copy
//! of this software and associated documentation files (the "Software"), to deal
//! in the Software without restriction, including without limitation the rights
//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
//! copies of the Software, and to permit persons to whom the Software is
//! furnished to do so, subject to the following conditions:
//!
//! The above copyright notice and this permission notice shall be included in all
//! copies or substantial portions of the Software.
//!
//! THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
//! SOFTWARE.
//! ```

pub mod abi;
#[cfg(test)]
mod tests;

use crate::Detected;
use crate::gpu_cards::{GpuDriver, GpuDrivers};
use crate::pci::{PciAddress, PciIds};
use abi::{
    CTRL_MODE_MANUAL, DeviceInfoParams, DevicesInfoFn, FLAG_DEFAULT, Handle, Manual,
    NO_IMPLEMENTATION, NOT_SUPPORTED, OK, ZONE_CONTROL_PARAMS_VER, ZONE_TYPE_COLOR_FIXED,
    ZONE_TYPE_RGB, ZONE_TYPE_RGBW, ZONE_TYPE_SINGLE_COLOR, ZONES_MAX, ZoneControlParams,
    ZoneInfoParams, ZonesControlFn, ZonesInfoFn,
};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb, ZoneInfo,
    ZoneLayout,
};
use std::any::Any;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The driver and module name.
pub const DRIVER: &str = "nvidia_illumination";

/// At most this many writes a second: 100 ms apart.
pub const MAX_FPS: f32 = 10.0;

/// The least time between two calls to a card's lighting functions.
pub const GAP: Duration = Duration::from_millis(30);

/// The NVAPI lighting functions this driver calls, as NVIDIA's headers declare
/// them: NVIDIA's own on Windows and Linux, a fake table in tests.
#[derive(Clone, Copy)]
pub(crate) struct Functions {
    pub zones_info: ZonesInfoFn,
    pub zones_control: ZonesControlFn,
    pub set_zones_control: ZonesControlFn,
    pub devices_info: Option<DevicesInfoFn>,
}

/// A GPU handle: a value NVAPI hands out, valid while its library is loaded.
#[derive(Clone, Copy)]
struct RawHandle(Handle);

// NVAPI may be called from any thread; the handle is never dereferenced here.
unsafe impl Send for RawHandle {}

/// Keeps at least [`GAP`] between two calls.
struct Pacer {
    gap: Duration,
    last: Option<Instant>,
}

impl Pacer {
    fn call<T>(&mut self, f: impl FnOnce() -> T) -> T {
        if let Some(wait) = self.last.and_then(|t| self.gap.checked_sub(t.elapsed())) {
            std::thread::sleep(wait);
        }
        let result = f();
        self.last = Some(Instant::now());
        result
    }
}

/// One card's lighting functions, called one at a time and paced.
pub(crate) struct Card {
    functions: Functions,
    handle: RawHandle,
    /// Keeps NVIDIA's library (or a test's fake card) alive while the functions
    /// are used.
    _keep: Arc<dyn Any + Send + Sync>,
    pacer: Pacer,
    /// Why NVIDIA's driver no longer reaches the card, after a status that says so.
    lost: Option<String>,
}

impl Card {
    pub(crate) fn new(
        functions: Functions,
        handle: Handle,
        keep: Arc<dyn Any + Send + Sync>,
    ) -> Self {
        Self {
            functions,
            handle: RawHandle(handle),
            _keep: keep,
            pacer: Pacer {
                gap: GAP,
                last: None,
            },
            lost: None,
        }
    }

    /// `status` as a device error, remembering why the card was lost if it says so.
    fn failed(&mut self, status: i32) -> DeviceError {
        let e = error(status);
        if matches!(e, DeviceError::Disconnected) {
            self.lost = Some(format!(
                "NVIDIA's driver no longer reaches the card ({}); it does so after it restarts",
                abi::status_text(status)
            ));
        }
        e
    }

    /// The card's lighting zones; `Err` is NVAPI's status.
    fn zones_info(&mut self) -> Result<Box<ZoneInfoParams>, i32> {
        let mut params = ZoneInfoParams::request();
        let (f, h) = (self.functions.zones_info, self.handle.0);
        // SAFETY: NVIDIA's function for this handle (or the test's fake), given a
        // request of the version and size it takes.
        let status = self.pacer.call(|| unsafe { f(h, &mut *params) });
        if status == OK {
            Ok(params)
        } else {
            Err(status)
        }
    }

    /// What every zone shows now: always the active values, never the stored
    /// defaults (`bDefault` clear in the request).
    fn zones_control(&mut self) -> Result<Box<ZoneControlParams>, i32> {
        let mut params = ZoneControlParams::request();
        let (f, h) = (self.functions.zones_control, self.handle.0);
        // SAFETY: as in `zones_info`.
        let status = self.pacer.call(|| unsafe { f(h, &mut *params) });
        if status == OK {
            Ok(params)
        } else {
            Err(status)
        }
    }

    /// The card's lighting devices, when the driver tells them.
    fn devices_info(&mut self) -> Option<Box<DeviceInfoParams>> {
        let f = self.functions.devices_info?;
        let mut params = DeviceInfoParams::request();
        let h = self.handle.0;
        // SAFETY: as in `zones_info`.
        let status = self.pacer.call(|| unsafe { f(h, &mut *params) });
        (status == OK).then_some(params)
    }

    /// The only write: `table`, checked against the allow-list ([`allowed`]) with
    /// `own`, the card's table as read, and `driven`, the zones Candela drives.
    /// A table the allow-list refuses doesn't go out.
    fn send(
        &mut self,
        table: &ZoneControlParams,
        own: &ZoneControlParams,
        driven: u32,
    ) -> DeviceResult<()> {
        allowed(table, own, driven)
            .map_err(|why| DeviceError::Protocol(format!("not sent: {why}")))?;
        // NVAPI may write into the table it is given: it gets a copy.
        let mut copy = Box::new(*table);
        let (f, h) = (self.functions.set_zones_control, self.handle.0);
        // SAFETY: as in `zones_info`.
        let status = self.pacer.call(|| unsafe { f(h, &mut *copy) });
        if status == OK {
            Ok(())
        } else {
            Err(self.failed(status))
        }
    }
}

/// The allow-list, checked by [`Card::send`] right before the only write.
/// `table` may go out only when
///
/// - it is a version-1 table of the active values (`bDefault` clear) with the
///   flags, zone count and reserved bytes of `own`, the card's own table as read;
/// - and each of its 32 zones is byte for byte the zone in `own`, or is a zone
///   Candela drives (bit `index` of `driven`) put in manual mode, with its type
///   and reserved bytes kept, nothing in its data but its type's manual values,
///   and a brightness of at most 100.
///
/// Anything else is refused: the stored defaults, a piecewise-linear effect
/// other than the card's own, another zone count or type, other bytes.
pub(crate) fn allowed(
    table: &ZoneControlParams,
    own: &ZoneControlParams,
    driven: u32,
) -> Result<(), String> {
    if table.version != ZONE_CONTROL_PARAMS_VER {
        return Err(format!("structure version {:#010x}", table.version));
    }
    if table.flags & FLAG_DEFAULT != 0 {
        return Err("the card's stored defaults".into());
    }
    if table.flags != own.flags {
        return Err(format!(
            "flags {:#x}, the card's are {:#x}",
            table.flags, own.flags
        ));
    }
    let count = table.num_illum_zones_control as usize;
    if table.num_illum_zones_control != own.num_illum_zones_control || count > ZONES_MAX {
        return Err(format!(
            "{count} zones, the card has {}",
            own.num_illum_zones_control
        ));
    }
    if table.rsvd != own.rsvd {
        return Err("the table's reserved bytes".into());
    }
    for (i, (zone, base)) in table.zones.iter().zip(&own.zones).enumerate() {
        if zone == base {
            continue;
        }
        if i >= count || driven & (1 << i) == 0 {
            return Err(format!("zone {i}, which Candela doesn't drive"));
        }
        if zone.zone_type != base.zone_type {
            return Err(format!(
                "zone {i} as type {}, it is {}",
                zone.zone_type, base.zone_type
            ));
        }
        if zone.rsvd != base.rsvd {
            return Err(format!("zone {i}'s reserved bytes"));
        }
        if zone.ctrl_mode != CTRL_MODE_MANUAL {
            return Err(format!("zone {i} in control mode {}", zone.ctrl_mode));
        }
        let Some(len) = abi::manual_len(zone.zone_type) else {
            return Err(format!("zone {i} of type {}", zone.zone_type));
        };
        if zone.data[len..].iter().any(|&b| b != 0) {
            return Err(format!("zone {i}: more than its manual values"));
        }
        let brightness = zone.data[len - 1];
        if brightness > 100 {
            return Err(format!("zone {i} at brightness {brightness}"));
        }
    }
    Ok(())
}

/// A failed status as a device error.
fn error(status: i32) -> DeviceError {
    match status {
        // NVIDIA_DEVICE_NOT_FOUND, INVALID_HANDLE, HANDLE_INVALIDATED,
        // EXPECTED_PHYSICAL_GPU_HANDLE: the card is gone or was reset.
        -6 | -8 | -10 | -101 => DeviceError::Disconnected,
        _ => DeviceError::Io(abi::status_text(status)),
    }
}

/// A zone Candela drives: its index in NVAPI's tables and its type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Driven {
    index: usize,
    zone_type: u32,
}

/// What a zone of `zone_type` shows for colour `c`: RGB and RGBW zones the colour
/// at full brightness (white off: Candela's colours are red, green and blue),
/// single- and fixed-colour zones the colour's brightness, its brightest channel
/// (as Candela's other one-colour lights take it).
fn manual_for(zone_type: u32, c: Rgb) -> Manual {
    match zone_type {
        ZONE_TYPE_RGB | ZONE_TYPE_RGBW => Manual {
            r: c.r,
            g: c.g,
            b: c.b,
            w: 0,
            brightness: 100,
        },
        _ => Manual {
            brightness: percent(c.r.max(c.g).max(c.b)),
            ..Manual::default()
        },
    }
}

/// 0..=255 as 0..=100, rounded.
fn percent(v: u8) -> u8 {
    ((u16::from(v) * 100 + 127) / 255) as u8
}

/// The zones' names: where each sits, numbered when two sit at the same place,
/// "Zone n" when NVAPI doesn't name the place.
fn zone_names(locations: &[(usize, u32)]) -> Vec<String> {
    let base: Vec<String> = locations
        .iter()
        .map(|&(index, location)| {
            abi::location_name(location)
                .map_or_else(|| format!("Zone {}", index + 1), str::to_string)
        })
        .collect();
    base.iter()
        .enumerate()
        .map(|(i, name)| {
            if base.iter().filter(|n| *n == name).count() > 1 {
                let nth = base[..=i].iter().filter(|n| *n == name).count();
                format!("{name} {nth}")
            } else {
                name.clone()
            }
        })
        .collect()
}

/// "A, B and C".
fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What Candela knows of a card before it opens its lighting.
pub(crate) struct CardFacts {
    /// NVAPI's index of the card.
    pub index: usize,
    /// The name the driver gives, such as "NVIDIA GeForce RTX 5090".
    pub name: Option<String>,
    pub ids: Option<PciIds>,
    pub address: Option<PciAddress>,
}

impl CardFacts {
    fn title(&self) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| "NVIDIA graphics card".into())
    }

    /// Where the card sits, as its device id has it after the driver's name:
    /// `pci-01:00.0`, or `nvapi-<index>` where NVAPI gives no address.
    fn key(&self) -> String {
        self.address
            .map_or_else(|| format!("nvapi-{}", self.index), |a| format!("pci-{a}"))
    }
}

/// The note for a card another driver of `on` may already light through the card's
/// I²C port, whose zones are then left alone; `None` for a card it doesn't. That is
/// a card one of those drivers knows, or a card whose PCI ids NVAPI doesn't give (on
/// Linux those drivers find cards by sysfs, so nothing shows such a card isn't one
/// of theirs). A card known only by ids that others carry too counts while that driver
/// has it, open or put aside by the user: `has` says so for the device's id.
fn lit_elsewhere(facts: &CardFacts, on: GpuDrivers, has: impl Fn(&str) -> bool) -> Option<String> {
    let title = facts.title();
    let Some(ids) = &facts.ids else {
        let mut makers: Vec<&str> = on.iter().map(GpuDriver::maker).collect();
        makers.dedup();
        if makers.is_empty() {
            return None;
        }
        let maker = makers.join(" or ");
        return Some(format!(
            "{title}: NVAPI doesn't give its PCI ids, so it may be a card the {maker} graphics \
             cards driver lights; its NVIDIA lighting zones are left alone while that driver \
             is on."
        ));
    };
    let card = on.find(ids)?;
    if card.shares_ids() && !has(&format!("{}:{}", card.driver().id(), facts.key())) {
        return None;
    }
    let by = match card.driver() {
        GpuDriver::Ene => "lit through its ENE controller (ASUS graphics cards driver)".to_string(),
        other => format!("lit by the {} graphics cards driver", other.maker()),
    };
    Some(format!(
        "{title}: {by}, so its NVIDIA lighting zones are left alone. Turn that driver off to use \
         the zones instead."
    ))
}

/// One NVIDIA card's lighting zones.
pub struct NvidiaIllumination {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// The zones Candela drives, in the order of `zones`.
    driven: Vec<Driven>,
    /// Bit n set when NVAPI's zone n is driven.
    mask: u32,
    card: Card,
    /// The card's own table: read when the card was opened and again by each
    /// `start`; `stop` hands it back.
    own: Box<ZoneControlParams>,
    /// The last table the card took; `None`: not known, the next frame goes out.
    shown: Option<Box<ZoneControlParams>>,
    started: bool,
    /// A table went out (or was tried) since `start`: `stop` hands back.
    written: bool,
    notes: Vec<String>,
}

/// Reads a card's lighting zones and opens it as a device. `Ok(None)`: the card
/// has no lighting zones (or the driver no such functions), and is left alone;
/// `Err`: a note for the user. Writes nothing.
pub(crate) fn open(
    mut card: Card,
    facts: &CardFacts,
) -> Result<Option<NvidiaIllumination>, String> {
    let title = facts.title();
    let info = match card.zones_info() {
        Ok(info) => info,
        Err(NOT_SUPPORTED | NO_IMPLEMENTATION) => return Ok(None),
        Err(status) => {
            return Err(format!(
                "{title}: its lighting zones could not be read ({})",
                abi::status_text(status)
            ));
        }
    };
    let n_info = (info.num_illum_zones as usize).min(ZONES_MAX);
    if n_info == 0 {
        return Ok(None);
    }
    let own = card.zones_control().map_err(|s| {
        format!(
            "{title}: its lighting could not be read ({})",
            abi::status_text(s)
        )
    })?;
    if let Err(why) = allowed(&own, &own, 0) {
        return Err(format!(
            "{title}: its lighting table can't be handed back as read ({why}); left alone"
        ));
    }
    let n_ctrl = (own.num_illum_zones_control as usize).min(ZONES_MAX);
    let devices = card.devices_info();

    let mut driven = Vec::new();
    let mut locations = Vec::new();
    let mut notes = vec!["Experimental: not yet tested on real hardware.".to_string()];
    for (i, zone) in info.zones[..n_info].iter().enumerate() {
        let what = format!(
            "Zone {} ({}{})",
            i + 1,
            abi::type_name(zone.zone_type),
            abi::location_name(zone.zone_location).map_or(String::new(), |l| format!(", {l}"))
        );
        // The control modes of the zone's lighting device, when the driver tells.
        let modes = devices.as_ref().and_then(|d| {
            let idx = usize::from(zone.illum_device_idx);
            (idx < (d.num_illum_devices as usize).min(abi::DEVICES_MAX))
                .then(|| d.devices[idx].ctrl_mode_mask)
        });
        let skip = if i >= n_ctrl {
            Some("the driver gives no control for it")
        } else if own.zones[i].zone_type != zone.zone_type {
            Some("the driver gives two different types for it")
        } else if abi::manual_len(zone.zone_type).is_none() {
            Some("Candela doesn't know its type")
        } else if modes.is_some_and(|m| m & (1 << CTRL_MODE_MANUAL) == 0) {
            Some("its lighting device takes no manual values")
        } else {
            None
        };
        match skip {
            Some(why) => notes.push(format!("{what} is left to the card: {why}.")),
            None => {
                driven.push(Driven {
                    index: i,
                    zone_type: zone.zone_type,
                });
                locations.push((i, zone.zone_location));
            }
        }
    }
    if driven.is_empty() {
        return Err(format!(
            "{title}: none of its {n_info} lighting zones takes colours from Candela; left alone"
        ));
    }
    let names = zone_names(&locations);
    let dim: Vec<&str> = driven
        .iter()
        .zip(&names)
        .filter(|(d, _)| matches!(d.zone_type, ZONE_TYPE_SINGLE_COLOR | ZONE_TYPE_COLOR_FIXED))
        .map(|(_, n)| n.as_str())
        .collect();
    if !dim.is_empty() {
        notes.push(format!(
            "{} {} one colour only: Candela sets {} brightness from each colour's brightness.",
            list(&dim),
            if dim.len() == 1 { "has" } else { "have" },
            if dim.len() == 1 { "its" } else { "their" },
        ));
    }
    if driven.iter().any(|d| d.zone_type == ZONE_TYPE_RGBW) {
        notes.push(
            "White LEDs stay off: Candela's colours are mixed from red, green and blue.".into(),
        );
    }
    notes.push(
        "When Candela stops, the card gets back the lighting it had when Candela took it; \
         nothing is stored on the card."
            .into(),
    );

    let key = facts.key();
    let location = format!(
        "NVAPI GPU {} (PCI {}){}, lighting zones",
        facts.index,
        facts
            .address
            .map_or_else(|| "address unknown".to_string(), |a| a.to_string()),
        facts.ids.map_or(String::new(), |ids| format!(", {ids}")),
    );
    let mask = driven.iter().fold(0u32, |m, d| m | 1 << d.index);
    Ok(Some(NvidiaIllumination {
        info: DeviceInfo {
            id: format!("{DRIVER}:{key}"),
            name: title,
            vendor: "NVIDIA".into(),
            kind: DeviceKind::Gpu,
            driver: DRIVER.into(),
            location,
            serial: None,
            firmware: None,
            product: None,
        },
        zones: names
            .into_iter()
            .map(|n| ZoneInfo::new(n, 1, ZoneLayout::Single))
            .collect(),
        driven,
        mask,
        card,
        own,
        shown: None,
        started: false,
        written: false,
        notes,
    }))
}

impl NvidiaIllumination {
    /// Whether `table`, read from the card, has the zones the card was opened with.
    fn same_zones(&self, table: &ZoneControlParams) -> bool {
        table.num_illum_zones_control == self.own.num_illum_zones_control
            && self
                .driven
                .iter()
                .all(|d| table.zones[d.index].zone_type == d.zone_type)
    }
}

impl Device for NvidiaIllumination {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        self.notes
            .iter()
            .fold(Capabilities::live(MAX_FPS), |c, n| c.with_note(n.clone()))
    }

    /// Reads what the card shows now: what `stop` hands back.
    fn start(&mut self) -> DeviceResult<()> {
        if !self.started {
            let own = self.card.zones_control().map_err(|s| self.card.failed(s))?;
            if !self.same_zones(&own) {
                return Err(DeviceError::Protocol(
                    "the card's lighting zones changed since it was opened; scan again".into(),
                ));
            }
            allowed(&own, &own, 0).map_err(|why| {
                DeviceError::Protocol(format!("the card's lighting table: {why}"))
            })?;
            self.own = own;
            self.started = true;
            self.written = false;
        }
        self.shown = None;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.driven.len() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours for {} zones",
                colors.len(),
                self.driven.len()
            )));
        }
        if !self.started {
            return Err(DeviceError::Protocol("not started".into()));
        }
        let mut table = self.own.clone();
        for (d, &c) in self.driven.iter().zip(colors) {
            abi::write_manual(&mut table.zones[d.index], manual_for(d.zone_type, c));
        }
        if self.shown.as_deref() == Some(&*table) {
            return Ok(());
        }
        self.written = true;
        self.shown = None;
        self.card.send(&table, &self.own, self.mask)?;
        self.shown = Some(table);
        Ok(())
    }

    /// Once more a second after the last change, in case the card dropped a write;
    /// not again after that: the card keeps its values until the PC sleeps or
    /// restarts, and the service starts the device afresh when it wakes.
    fn resend(&self) -> Resend {
        Resend {
            first: Some(Duration::from_secs(1)),
            every: None,
        }
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn lost_because(&self) -> Option<String> {
        self.card.lost.clone()
    }

    /// Hands back the card's own table as read by `start`, if anything was sent.
    fn stop(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        self.started = false;
        self.shown = None;
        if !std::mem::take(&mut self.written) {
            return Ok(());
        }
        let own = self.own.clone();
        self.card.send(&own, &own, self.mask)
    }
}

/// Finds the NVIDIA cards whose driver lists lighting zones and opens them.
/// `on`: the I²C drivers that are on, whose cards are skipped. Cards
/// whose device is in `opts.skip` (it runs, or is turned off) are left alone.
#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn detect(opts: &crate::DetectOptions, on: GpuDrivers, out: &mut Detected) {
    use crate::nvapi::library::Api;

    let api = match Api::shared() {
        Ok(api) => api,
        Err(e) => {
            missing_library(e, out);
            return;
        }
    };
    let gpus = match api.gpus() {
        Ok(gpus) => gpus,
        Err(e) => {
            out.notes.push(e);
            return;
        }
    };
    if gpus.is_empty() {
        return;
    }
    let Some(functions) = functions(&api) else {
        out.notes.push(
            "this NVIDIA driver has no lighting zone functions (NVAPI's illumination zones): \
             NVIDIA card lighting unavailable"
                .into(),
        );
        return;
    };
    let keep: Arc<dyn Any + Send + Sync> = api.clone();
    for gpu in gpus {
        let facts = CardFacts {
            index: gpu.index,
            name: api.full_name(gpu.handle),
            ids: gpu.ids,
            address: gpu.address,
        };
        let has = |id: &str| {
            opts.skip.iter().any(|s| s == id) || out.devices.iter().any(|d| d.info().id == id)
        };
        if let Some(note) = lit_elsewhere(&facts, on, has) {
            out.notes.push(note);
            continue;
        }
        if opts.skips(DRIVER, &facts.key()) {
            continue;
        }
        let card = Card::new(functions, gpu.handle.raw(), keep.clone());
        match open(card, &facts) {
            Ok(Some(device)) => out.devices.push(Box::new(device)),
            Ok(None) => tracing::debug!("{}: no lighting zones", facts.title()),
            Err(note) => out.notes.push(note),
        }
    }
}

/// The lighting functions of the loaded library, if the driver has them.
#[cfg(any(windows, target_os = "linux"))]
fn functions(api: &crate::nvapi::library::Api) -> Option<Functions> {
    use std::ffi::c_void;
    use std::mem::transmute;
    // SAFETY (all four): each pointer is the NVAPI function with that id, whose C
    // signature (cdecl) matches the type.
    Some(Functions {
        zones_info: unsafe {
            transmute::<*mut c_void, ZonesInfoFn>(api.function(abi::ID_ILLUM_ZONES_GET_INFO)?)
        },
        zones_control: unsafe {
            transmute::<*mut c_void, ZonesControlFn>(api.function(abi::ID_ILLUM_ZONES_GET_CONTROL)?)
        },
        set_zones_control: unsafe {
            transmute::<*mut c_void, ZonesControlFn>(api.function(abi::ID_ILLUM_ZONES_SET_CONTROL)?)
        },
        devices_info: api
            .function(abi::ID_ILLUM_DEVICES_GET_INFO)
            .map(|p| unsafe { transmute::<*mut c_void, DevicesInfoFn>(p) }),
    })
}

/// NVAPI didn't load: on Windows there is then no NVIDIA driver, so no NVIDIA card
/// to light, and nothing to say.
#[cfg(windows)]
fn missing_library(e: String, _out: &mut Detected) {
    tracing::debug!("NVIDIA lighting zones: {e}");
}

/// NVAPI didn't load: a PC with an NVIDIA graphics card gets the note (its driver
/// may be older than 525, or not NVIDIA's), others nothing.
#[cfg(target_os = "linux")]
fn missing_library(e: String, out: &mut Detected) {
    if nvidia_card_present() {
        out.notes.push(e);
    } else {
        tracing::debug!("NVIDIA lighting zones: {e}");
    }
}

/// Whether sysfs lists an NVIDIA display controller. Only reads sysfs.
#[cfg(target_os = "linux")]
fn nvidia_card_present() -> bool {
    let Ok(entries) = std::fs::read_dir("/sys/bus/pci/devices") else {
        return false;
    };
    entries.flatten().any(|entry| {
        let read =
            |file: &str| std::fs::read_to_string(entry.path().join(file)).unwrap_or_default();
        read("vendor").trim().eq_ignore_ascii_case("0x10de")
            && read("class").trim().starts_with("0x03")
    })
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn detect(_opts: &crate::DetectOptions, _on: GpuDrivers, out: &mut Detected) {
    out.notes
        .push("NVIDIA lighting zones are only available on Windows and Linux".into());
}

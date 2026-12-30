//! ASUS ROG and TUF laptops' keyboards on USB, with the light bar, lid logo, lid
//! edges and rear glow they also drive.
//!
//! **Experimental**, untested on real hardware. Written from
//! `docs/protocols/asus-laptop.md` alone.
//!
//! # The keyboards
//!
//! One vendor report (5D, up to 64 bytes) carries everything. The keyboard's reply
//! to a capability query says how it is lit; one that doesn't answer is looked up
//! by the laptop's board name (`boards.rs`):
//!
//! - **per key**: 178 slots in eleven blocks and one for the extra lights, the
//!   keys by model family (`layout.rs`), and three blocks for a rear strip;
//! - **four zones** with six light-bar segments, in one message;
//! - **one zone**, in one message;
//! - **without a direct mode**: one of the keyboard's effects, or a static colour,
//!   followed by "set", which shows it.
//!
//! The direct mode is live only. Nothing hands the keyboard back to its stored
//! effect: the last colours stay until the laptop restarts.
//!
//! # Quirks
//!
//! - "Set" without "apply" isn't known to store anything, but nobody has proven it
//!   (section 14, question 1). Keyboards without a direct mode therefore get a
//!   colour only when it changes, at most twice a second.
//! - On Linux the kernel greets the keyboard; elsewhere Candela does, before its
//!   query.
//! - Some keyboards have one colour, driven by the red value.
//! - One USB id also carries the Slash light bar of newer laptops, on a report 5D
//!   of 128 bytes: an interface with that gets nothing.
//!
//! # Left out
//!
//! - Laptops whose keyboard has an HID LampArray collection:
//!   [`crate::hid_lamparray`] lights them (`laptop_usb.rs`).
//! - The AniMe Matrix, the Slash bar, and TUF keyboards lit through the firmware
//!   (ACPI/WMI).
//! - "Apply", power-state lighting, the keyboard's brightness level, and every
//!   other message of the description's section 11.
//!
//! ASUS motherboards ([`crate::asus_aura_usb`]) and mice
//! ([`crate::asus_rog_mouse`]) have the same vendor id and other products.

mod boards;
mod layout;
mod messages;
#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{HidIo, classify};
use crate::laptop_usb::{self, Meta, report_len};
use boards::{Abilities, EFFECTS, Laptop, Variant};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_LAYOUT, OPTION_GROUP_LIGHTING, Resend, Rgb, ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;
use layout::{FAMILIES, Family, Layout, Place};
use messages::{EFFECT_LEN, Gate, ID, LEN, REAR, Report, SLOTS, STATIC, Speaks, Speed, ZONE_SLOTS};
use std::time::Duration;

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "asus_laptop_keyboard";

const VID: u16 = 0x0B05;
/// The usage page of the lighting collection.
const PAGE: u16 = 0xFF31;
/// The Zephyrus Duo's keyboard: other interfaces reuse the report id for input.
const DUO: u16 = 0x1CE6;
const DUO_INTERFACE: i32 = 2;

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "ASUS",
        name,
        vid: VID,
        pid: Some(pid),
        interface: if pid == DUO {
            Some(DUO_INTERFACE)
        } else {
            None
        },
        usage_page: Some(PAGE),
        usage: None,
        collection: None,
        experimental: true,
    }
}

pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x19B6, "ROG laptop keyboard"),
    entry(0x1866, "ROG laptop keyboard (2020 to 2021)"),
    entry(0x1854, "ROG laptop keyboard (before 2021)"),
    entry(0x1869, "FX503 laptop keyboard"),
    entry(0x1837, "ROG laptop keyboard (older)"),
    entry(0x1822, "ROG laptop keyboard (older)"),
    entry(0x1A30, "ROG Flow Z13 keyboard"),
    entry(0x18C6, "ROG laptop light bar"),
    entry(DUO, "ROG Zephyrus Duo keyboard"),
    entry(0x1CD7, "ROG Zephyrus Duo keyboard"),
    entry(0x1CD8, "ROG Zephyrus Duo keyboard"),
    entry(0x1B6E, "ROG laptop keyboard"),
    entry(0x1B2C, "ROG laptop keyboard"),
    entry(0x8854, "ROG laptop keyboard"),
    entry(0x1CE7, "ROG laptop keyboard"),
    entry(0x1BF2, "ROG laptop keyboard"),
    entry(0x1BF3, "ROG laptop keyboard"),
];

const NOTE: &str = "Candela stores nothing in the keyboard. When Candela stops, the last colours \
    stay until the laptop restarts. Armoury Crate, G-Helper and asusctl must not set the \
    lighting at the same time.";

/// No source gives the hardware's limit; a per-key frame takes about 30 ms.
const DIRECT_FPS: f32 = 20.0;
/// Whether "set" ever stores is open, so it goes out rarely.
const EFFECT_FPS: f32 = 2.0;

/// Tries at the capability query.
const TRIES: usize = 3;

const OPTION_KEYBOARD: &str = "keyboard";
const OPTION_KEYS: &str = "key_layout";
const OPTION_EFFECT: &str = "effect";
const OPTION_SPEED: &str = "speed";
const OPTION_COLOUR: &str = "colour";
const OPTION_SECOND: &str = "second_colour";
const DETECTED: &str = "Detected";
const ANSI: &str = "ANSI";
const ISO: &str = "ISO";
const CANDELA: &str = "Candela";
const SPEEDS: [(&str, Speed); 3] = [
    ("Slow", Speed::Slow),
    ("Medium", Speed::Medium),
    ("Fast", Speed::Fast),
];
const WHITE: Rgb = Rgb::new(0xFF, 0xFF, 0xFF);
const BLACK: Rgb = Rgb::new(0, 0, 0);

/// The pauses the keyboard gets.
#[derive(Clone, Copy, Debug)]
struct Timing {
    /// After the direct mode's start.
    start: Duration,
    /// After each block of a per-key frame.
    block: Duration,
    /// Between tries at the query.
    retry: Duration,
}

const TIMING: Timing = Timing {
    start: Duration::from_millis(50),
    block: Duration::from_millis(1),
    retry: Duration::from_millis(50),
};

fn pause(d: Duration) {
    if !d.is_zero() {
        std::thread::sleep(d);
    }
}

/// The keyboard behind its allow-list. [`Port::send`] is the only place in this
/// driver that writes to it, and the gate checks every report right before it goes
/// out.
struct Port<I> {
    io: I,
    gate: Gate,
}

impl<I: HidIo> Port<I> {
    /// Sends `report` at the length the keyboard declares.
    fn send(&mut self, report: &Report) -> DeviceResult<()> {
        let (report, cut) = report.split_at(self.gate.len().min(LEN));
        if cut.iter().any(|&b| b != 0) {
            return Err(DeviceError::Protocol("longer than its report".into()));
        }
        self.gate.check(report).map_err(DeviceError::Protocol)?;
        self.io.send_feature_report(report).map_err(classify)
    }

    /// The reply to the capability query. A reply that is the query itself, or
    /// another report's, is no answer.
    fn ask(&mut self, retry: Duration) -> DeviceResult<Option<Report>> {
        let query = messages::query();
        for i in 0..TRIES {
            if i > 0 {
                pause(retry);
            }
            let mut reply = [0u8; LEN];
            reply[0] = ID;
            let got = self
                .send(&query)
                .and_then(|()| self.io.get_feature_report(&mut reply).map_err(classify));
            match got {
                Ok(_) if reply[..4] == query[..4] && reply[4..] != query[4..] => {
                    return Ok(Some(reply));
                }
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                _ => {}
            }
        }
        Ok(None)
    }
}

/// A keyboard's own effect with its settings.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Own {
    /// `None`: Candela's colour, as the static effect.
    code: Option<u8>,
    speed: Speed,
    first: Rgb,
    second: Rgb,
}

struct LaptopKeyboard<I> {
    port: Port<I>,
    timing: Timing,
    info: DeviceInfo,
    can: Abilities,
    /// The light bar's order in a four-zone frame is the other way round.
    bar_reversed: bool,
    detected: Family,
    family: Option<Family>,
    iso: Option<bool>,
    zones: Vec<ZoneInfo>,
    /// Where a per-key keyboard's LEDs go; empty for the others.
    places: Vec<Place>,
    own: Own,
    /// The reports of the last frame; `None`: unknown, so the next one goes out.
    shown: Option<Vec<Report>>,
}

impl<I: HidIo> LaptopKeyboard<I> {
    fn connect(
        io: I,
        len: usize,
        pid: u16,
        greet: bool,
        laptop: &Laptop,
        info: DeviceInfo,
        timing: Timing,
    ) -> Result<Self, String> {
        let mut port = Port {
            io,
            gate: Gate::new(len),
        };
        let failed = |e| format!("the keyboard's lighting doesn't answer: {e}");
        let mut reply = None;
        if boards::is_asked(pid) && len == LEN {
            if greet {
                port.send(&messages::greet()).map_err(failed)?;
            }
            reply = port.ask(timing.retry).map_err(failed)?;
        }
        let mut can = boards::abilities(pid, reply.as_ref().map(|r| &r[..]), laptop);
        if len < LEN && !matches!(can.variant, Variant::Effects(_)) {
            // Direct frames don't fit its report.
            can.variant = Variant::Effects("");
        }
        let speaks = match can.variant {
            Variant::PerKey => Speaks::PerKey {
                rear: can.areas.rear,
            },
            Variant::FourZones => Speaks::FourZones {
                start: u8::from(!can.early),
            },
            Variant::OneZone => Speaks::OneZone,
            Variant::Effects(letters) => Speaks::Effects(
                std::iter::once(STATIC)
                    .chain(effects(letters).map(|e| e.1))
                    .collect(),
            ),
        };
        port.gate.set(speaks);
        let mut keyboard = Self {
            port,
            timing,
            info,
            can,
            bar_reversed: laptop.named("G513"),
            detected: Family::of(laptop),
            family: None,
            iso: None,
            zones: Vec::new(),
            places: Vec::new(),
            own: Own {
                code: None,
                speed: Speed::Medium,
                first: WHITE,
                second: BLACK,
            },
            shown: None,
        };
        keyboard.lay_out();
        Ok(keyboard)
    }

    fn lay_out(&mut self) {
        self.shown = None;
        self.places.clear();
        self.zones = match self.can.variant {
            Variant::PerKey => {
                let family = self.family.unwrap_or(self.detected);
                let iso = self.iso.unwrap_or(self.can.iso);
                let layout = Layout::per_key(family, iso, self.can.areas);
                self.places = layout.places;
                layout.zones
            }
            Variant::FourZones => layout::four_zones(self.has_bar()),
            Variant::OneZone | Variant::Effects(_) => {
                vec![ZoneInfo::new("Keyboard", 1, ZoneLayout::Single)]
            }
        };
    }

    /// Whether a four-zone keyboard has the light bar: all of the listed ones do.
    fn has_bar(&self) -> bool {
        self.can.areas.bar.unwrap_or(true)
    }

    /// The colour as the keyboard can show it.
    fn lit(&self, c: Rgb) -> Rgb {
        if self.can.red_only {
            Rgb::new(c.r.max(c.g).max(c.b), 0, 0)
        } else {
            c
        }
    }

    /// The reports that show a frame.
    fn frame(&self, colors: &[Rgb]) -> Vec<Report> {
        let lit: Vec<Rgb> = colors.iter().map(|&c| self.lit(c)).collect();
        match self.can.variant {
            Variant::PerKey => {
                let (mut slots, mut rear) = ([BLACK; SLOTS], [BLACK; REAR]);
                for (place, c) in self.places.iter().zip(lit) {
                    match *place {
                        Place::Slot(s) => slots[usize::from(s)] = c,
                        Place::Rear(l) => rear[usize::from(l)] = c,
                    }
                }
                let mut out = messages::per_key(&slots);
                if self.can.areas.rear {
                    out.extend(messages::rear(&rear));
                }
                out
            }
            Variant::FourZones => {
                let mut slots = [BLACK; ZONE_SLOTS];
                slots[..4].copy_from_slice(&lit[..4]);
                if self.has_bar() {
                    slots[6..].copy_from_slice(&lit[4..]);
                    if !self.bar_reversed {
                        slots[6..].reverse();
                    }
                }
                vec![messages::four_zones(&slots)]
            }
            Variant::OneZone => vec![messages::one_zone(lit[0])],
            Variant::Effects(_) => {
                let own = self.own;
                let effect = match own.code {
                    None => messages::effect(STATIC, lit[0], Speed::Medium, BLACK),
                    Some(code) => {
                        let (first, second) = (self.lit(own.first), self.lit(own.second));
                        messages::effect(code, first, own.speed, second)
                    }
                };
                vec![effect, messages::set()]
            }
        }
    }

    fn led_count(&self) -> usize {
        self.zones.iter().map(|z| z.led_count).sum()
    }

    fn layout_options(&self) -> Vec<DeviceOption> {
        let name = |family| FAMILIES.iter().find(|f| f.1 == family).map(|f| f.0);
        let names: Vec<&str> = std::iter::once(DETECTED)
            .chain(FAMILIES.iter().map(|f| f.0))
            .collect();
        let mut out = vec![DeviceOption::choice(
            OPTION_KEYBOARD,
            "Keyboard",
            "Whose keys the laptop has, if the wrong ones are drawn.",
            &names,
            self.family.and_then(name).unwrap_or(DETECTED),
            DETECTED,
        )];
        if self.family.unwrap_or(self.detected).knows_iso() {
            let value = match self.iso {
                None => DETECTED,
                Some(false) => ANSI,
                Some(true) => ISO,
            };
            out.push(DeviceOption::choice(
                OPTION_KEYS,
                "Keyboard layout",
                "Which keys the keyboard has, if it was detected wrong.",
                &[DETECTED, ANSI, ISO],
                value,
                DETECTED,
            ));
        }
        out.into_iter()
            .map(|o| o.in_group(OPTION_GROUP_LAYOUT))
            .collect()
    }

    fn effect_options(&self, letters: &str) -> Vec<DeviceOption> {
        let names: Vec<&str> = std::iter::once(CANDELA)
            .chain(effects(letters).map(|e| e.0))
            .collect();
        if names.len() == 1 {
            return Vec::new();
        }
        let own = self.own;
        let effect = effects(letters)
            .find(|e| Some(e.1) == own.code)
            .map_or(CANDELA, |e| e.0);
        let speed = SPEEDS
            .iter()
            .find(|s| s.1 == own.speed)
            .map_or(SPEEDS[1].0, |s| s.0);
        [
            DeviceOption::choice(
                OPTION_EFFECT,
                "Effect",
                "Candela's lighting, or an effect the keyboard plays by itself.",
                &names,
                effect,
                CANDELA,
            ),
            DeviceOption::choice(
                OPTION_SPEED,
                "Speed",
                "How fast the keyboard's own effect runs.",
                &SPEEDS.map(|s| s.0),
                speed,
                SPEEDS[1].0,
            ),
            DeviceOption::color(
                OPTION_COLOUR,
                "Colour",
                "The colour of the keyboard's own effect.",
                own.first,
                WHITE,
            ),
            DeviceOption::color(
                OPTION_SECOND,
                "Second colour",
                "The other colour of the keyboard's own breathing effect.",
                own.second,
                BLACK,
            ),
        ]
        .map(|o| o.in_group(OPTION_GROUP_LIGHTING))
        .to_vec()
    }
}

/// The effects behind the letters of a board's list: name and code.
fn effects(letters: &str) -> impl Iterator<Item = (&'static str, u8)> {
    EFFECTS
        .iter()
        .filter(move |e| letters.contains(e.0))
        .map(|e| (e.1, e.2))
}

impl<I: HidIo> Device for LaptopKeyboard<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let fps = match self.can.variant {
            Variant::Effects(_) => EFFECT_FPS,
            _ => DIRECT_FPS,
        };
        Capabilities::live(fps).with_note(NOTE)
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        self.port.gate.open();
        let kind = match self.can.variant {
            Variant::PerKey => 0,
            Variant::FourZones => u8::from(!self.can.early),
            Variant::OneZone => 1,
            Variant::Effects(_) => return Ok(()),
        };
        self.port.send(&messages::start(kind))?;
        pause(self.timing.start);
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.led_count() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {}",
                colors.len(),
                self.led_count()
            )));
        }
        let frame = self.frame(colors);
        if self.shown.as_ref() == Some(&frame) {
            return Ok(());
        }
        self.shown = None;
        for report in &frame {
            self.port.send(report)?;
            if self.can.variant == Variant::PerKey {
                pause(self.timing.block);
            }
        }
        self.shown = Some(frame);
        Ok(())
    }

    /// Direct frames once more after the lighting stops changing; the keyboard
    /// keeps them. An effect only when it changes.
    fn resend(&self) -> Resend {
        match self.can.variant {
            Variant::Effects(_) => Resend::NEVER,
            _ => Resend {
                every: None,
                ..Resend::DEFAULT
            },
        }
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn options(&self) -> Vec<DeviceOption> {
        match self.can.variant {
            Variant::PerKey => self.layout_options(),
            Variant::Effects(letters) => self.effect_options(letters),
            _ => Vec::new(),
        }
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let bad = || DeviceError::Unsupported(format!("invalid value {value} for {key}"));
        let checked = self
            .options()
            .iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?
            .check(value)?;
        let text = checked.as_str().unwrap_or_default();
        let colour = || serde_json::from_value::<Rgb>(checked.clone()).map_err(|_| bad());
        match key {
            OPTION_KEYBOARD => {
                self.family = FAMILIES.iter().find(|f| f.0 == text).map(|f| f.1);
                self.lay_out();
            }
            OPTION_KEYS => {
                self.iso = match text {
                    ANSI => Some(false),
                    ISO => Some(true),
                    _ => None,
                };
                self.lay_out();
            }
            OPTION_EFFECT => {
                self.own.code = EFFECTS.iter().find(|e| e.1 == text).map(|e| e.2);
            }
            OPTION_SPEED => {
                self.own.speed = SPEEDS.iter().find(|s| s.0 == text).ok_or_else(bad)?.1;
            }
            OPTION_COLOUR => self.own.first = colour()?,
            _ => self.own.second = colour()?,
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.port.gate.close();
        self.shown = None;
        Ok(())
    }
}

/// The length of an interface's lighting report, if it is a keyboard's: the Slash
/// light bar has the same report id with 128 bytes.
fn check_reports(desc: &[u8]) -> Result<usize, String> {
    match report_len(desc, Kind::Feature, ID) {
        Some(len @ EFFECT_LEN..=LEN) => Ok(len),
        Some(len) => Err(format!(
            "its feature report 5D has {len} bytes, so it isn't a keyboard"
        )),
        None => Err("it has no feature report 5D".to_string()),
    }
}

/// The laptop's product name, from the firmware.
fn product_name() -> Option<String> {
    #[cfg(target_os = "linux")]
    let name = std::fs::read_to_string("/sys/class/dmi/id/product_name").ok();
    #[cfg(windows)]
    let name = crate::asus_aura_usb::windows_bios_value("SystemProductName");
    #[cfg(not(any(target_os = "linux", windows)))]
    let name: Option<String> = None;
    name.map(|n| n.trim().to_string())
}

/// The collections of keyboard `pid` that may take the lighting reports.
fn lighting(pid: u16, interface: i32, usage_page: u16) -> bool {
    usage_page == PAGE && (pid != DUO || interface == DUO_INTERFACE)
}

/// The keyboard a device is, by its real USB ids (also when a device rule matched
/// them).
fn entry_of(info: &hidapi::DeviceInfo) -> Option<&'static SupportedDevice> {
    SUPPORTED
        .iter()
        .find(|e| info.vendor_id() == e.vid && e.pid == Some(info.product_id()))
}

/// The collection a device of this driver is named after, its id in the settings,
/// when detection matched `info`: the one [`open`] opens
/// ([`crate::laptop_usb::named_after`]), so a device that couldn't be opened is
/// known by the id it has when it is.
pub(crate) fn named_after(api: &HidApi, info: &hidapi::DeviceInfo) -> hidapi::DeviceInfo {
    if entry_of(info).is_none() {
        return info.clone();
    }
    let pid = info.product_id();
    laptop_usb::named_after(api, info, |i| lighting(pid, i.interface_number(), i.usage_page()), check_reports)
}

/// Opens one matched HID interface.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, _entry: &'static SupportedDevice) -> Opened {
    (open_keyboard(api, info), Vec::new())
}

fn open_keyboard(api: &HidApi, info: &hidapi::DeviceInfo) -> Result<Box<dyn Device>, String> {
    let pid = info.product_id();
    let entry = entry_of(info).ok_or_else(|| {
        format!(
            "{:04x}:{pid:04x} is none of the keyboards this driver knows",
            info.vendor_id()
        )
    })?;
    let (io, at, len) = laptop_usb::open_lighting(
        api,
        info,
        |i| lighting(pid, i.interface_number(), i.usage_page()),
        check_reports,
    )?;
    let laptop = Laptop {
        board: crate::asus_aura_usb::board_name().unwrap_or_default(),
        product: product_name().unwrap_or_default(),
    };
    let meta = Meta::of(DRIVER, &at, false);
    let info = DeviceInfo {
        id: meta.id,
        name: entry.name.to_string(),
        vendor: entry.vendor.to_string(),
        kind: DeviceKind::Keyboard,
        driver: DRIVER.to_string(),
        location: meta.location,
        serial: meta.serial,
        firmware: None,
        product: None,
    };
    // Linux's own driver greets the keyboard when it binds it.
    let greet = !cfg!(target_os = "linux");
    let keyboard = LaptopKeyboard::connect(io, len, pid, greet, &laptop, info, TIMING)?;
    Ok(Box::new(keyboard))
}

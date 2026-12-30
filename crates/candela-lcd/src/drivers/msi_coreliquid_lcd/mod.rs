//! The screens of MSI's MEG Coreliquid S360 and S280 and Coreliquid X360 and X240
//! coolers: the page of numbers they draw themselves, with values from the PC.
//!
//! **Experimental**, untested on real hardware. Built from
//! `docs/protocols/msi-coreliquid.md` alone: its section 0.1 decides what is sent.
//!
//! - **The protocol in short.** The screen is a USB device of its own beside the
//!   cooler's controller (`candela_drivers::msi_coreliquid`). HID report `01`, 64 bytes,
//!   goes out on the control pipe, and an answer is asked for there too ([`wire`]).
//! - **What it shows:** up to five values in one of three designs. The screen names each
//!   value itself, so every slot has a role of its own ([`ROLES`]) and an empty one
//!   isn't shown.
//! - **Start:** the screen's state, which has to be idle, then what it shows. The page
//!   goes out only when another one shows, or other values, and **at most once per
//!   start**: one test says that the screen keeps it for good. Later choices wait for the
//!   next start. After [`PAGES_MAX`] in a row that the screen never showed as sent none
//!   goes out until the user turns it off and on ([`turned_off`]).
//! - **While it runs:** the values three times a second, and a look at the state every
//!   [`LOOK`]: nothing goes to a screen that is busy.
//! - **Stop:** all values 0. The page stays. Another program has to put the user's own
//!   page back, so the screens are off, and not even opened, until the user turns them
//!   on ([`super::off_at_first`]).
//! - **Nothing is uploaded or stored:** every picture goes to the screen's memory, so
//!   there are none. The backlight isn't touched either.
//!
//! Not driven: the wide screens of the D360 and D240 (`8DBF`, `D085`), on which the
//! designs may not fit (question 3 of the description), and the K360's, which belongs to
//! its controller.

mod wire;

#[cfg(test)]
mod tests;

use super::SupportedLcd;
use crate::clock::{Clock, SystemClock};
use crate::device::{
    HwMonitorCaps, HwMonitorLayout, HwSlot, LcdCapabilities, LcdDevice, LcdInfo, LcdMode, LcdShape,
};
use crate::segment::{Measure, Measured, whole};
use crate::transport::hid::{open_error, physical_key, stable_id};
use candela_core::{DeviceError, DeviceResult};
use candela_drivers::hid_lamparray::descriptor::{self, Kind};
use candela_drivers::hid_util::{self, HidIo};
use hidapi::HidApi;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use wire::{DESIGNS, Message, NEWER, PLACES, Page, SHOWN_MAX, State};

/// Driver name used in [`SupportedLcd::driver`].
pub const DRIVER: &str = "msi_coreliquid_lcd";

const HOLDERS: &str = "MSI Center may hold the screen; quit it and retry";

const fn entry(vid: u16, pid: u16, name: &'static str) -> SupportedLcd {
    SupportedLcd {
        driver: DRIVER,
        vendor: "MSI",
        name,
        vid,
        pid,
        hid_interface: None,
        usb_bulk: false,
        experimental: true,
    }
}

const MSI: u16 = 0x0DB0;
/// MSI's older vendor id, under which its software knows the S360's screen too.
const MSI_OLD: u16 = 0x1462;
const S360: u16 = 0x9BA6;

/// Devices handled by this driver.
pub const SUPPORTED: &[SupportedLcd] = &[
    entry(MSI, S360, "MEG Coreliquid S360 screen"),
    entry(MSI_OLD, S360, "MEG Coreliquid S360 screen"),
    entry(MSI, 0x75B6, "MEG Coreliquid S280 screen"),
    entry(MSI, 0x5259, "Coreliquid X360 screen"),
    entry(MSI, 0xC7B2, "Coreliquid X240 screen"),
];

/// The first firmware that knows the values from [`NEWER`] on (section 0.1).
fn newer_firmware(entry: &SupportedLcd) -> u32 {
    match (entry.vid, entry.pid) {
        (MSI_OLD, S360) => 7,
        (_, 0x5259 | 0xC7B2) => 3,
        _ => 10,
    }
}

/// What one slot is on the screen: the value's place there and its unit.
struct Role {
    label: &'static str,
    place: usize,
    unit: Measure,
    /// What Candela fills it with until the user picks something.
    first: &'static str,
}

const fn role(label: &'static str, place: usize, unit: Measure, first: &'static str) -> Role {
    Role {
        label,
        place,
        unit,
        first,
    }
}

/// The slots, as many as the service has. Left out: the clocks, frames per second and
/// the power supply's values.
const ROLES: [Role; 8] = [
    role("CPU temperature", 1, Measure::Celsius, "{cpu.temp:0} °C"),
    role("CPU load", 13, Measure::Percent, "{cpu.load:0} %"),
    role("GPU temperature", 14, Measure::Celsius, "{gpu.temp:0} °C"),
    role("GPU load", 3, Measure::Percent, "{gpu.load:0} %"),
    role("Liquid temperature", 8, Measure::Celsius, ""),
    role("Pump speed", 4, Measure::Rpm, ""),
    role("Radiator fan speed", 5, Measure::Rpm, ""),
    role("Pump cap fan speed", 6, Measure::Rpm, ""),
];

/// The one layout; the designs are its themes.
const LAYOUT: &str = "values";
const LABEL_MAX: usize = 32;
const VALUE_MAX: usize = 32;

/// The service calls [`LcdDevice::keepalive`] every half of this: three times a second,
/// as often as MSI Center sends values.
const KEEPALIVE_MS: u32 = 666;
const VALUES_GAP: Duration = Duration::from_millis(300);
/// How often the screen is asked for its state while it runs.
const LOOK: Duration = Duration::from_secs(5);
/// Between a message and the look at what came of it. (Nobody timed the screen.)
const PAGE_WAIT: Duration = Duration::from_millis(300);
const ANSWER_GAP: Duration = Duration::from_millis(10);
/// The answer to an earlier question may still be there: asked for again so often.
const ANSWER_TRIES: u32 = 20;
const ANSWER_WAIT: Duration = Duration::from_millis(500);

/// Pages in a row that a screen didn't show as sent, by its id. Kept here, as each
/// opening is a new [`NumbersScreen`]: one that is lost again and again would get a page
/// every time.
static UNSHOWN: Mutex<BTreeMap<String, u32>> = Mutex::new(BTreeMap::new());
const PAGES_MAX: u32 = 3;

fn unshown() -> MutexGuard<'static, BTreeMap<String, u32>> {
    UNSHOWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// The user turned a screen off: it may get its page again once it is back on.
pub fn turned_off(id: &str) {
    unshown().remove(id);
}

/// The way to an open screen.
pub struct Link {
    pub io: Box<dyn HidIo>,
    /// The length of its answers, with the report's id.
    pub answer_len: usize,
}

type Opener = Box<dyn FnMut() -> DeviceResult<Link> + Send>;

/// One cooler's screen.
pub struct NumbersScreen {
    info: LcdInfo,
    opener: Opener,
    clock: Arc<dyn Clock>,
    link: Option<Link>,
    newer_firmware: u32,
    firmware: Option<u32>,
    /// When it was last asked for its state, and whether it was busy.
    looked: Option<Instant>,
    busy: bool,
    /// Its page of values, while that shows.
    page: Option<Page>,
    /// This start's one page went out, or none may any more.
    switched: bool,
    design: Option<u8>,
    slots: Vec<HwSlot>,
    /// When values last went out.
    sent: Option<Instant>,
}

impl NumbersScreen {
    pub fn new(info: LcdInfo, opener: Opener, newer_firmware: u32, clock: Arc<dyn Clock>) -> Self {
        Self {
            info,
            opener,
            clock,
            link: None,
            newer_firmware,
            firmware: None,
            looked: None,
            busy: false,
            page: None,
            switched: false,
            design: None,
            slots: Vec::new(),
            sent: None,
        }
    }

    /// Whether the screen has a value at this place, as far as it is known.
    fn has(&self, place: usize) -> bool {
        place < NEWER || self.firmware.is_none_or(|f| f >= self.newer_firmware)
    }

    fn link(&mut self) -> DeviceResult<&mut Link> {
        self.link.as_mut().ok_or(DeviceError::Disconnected)
    }

    /// The only write.
    fn send(&mut self, m: Message) -> DeviceResult<()> {
        let newer = self.firmware.is_some() && self.has(NEWER);
        wire::allowed(&m, newer).map_err(DeviceError::Protocol)?;
        self.link()?.io.send_output_report(&m)
    }

    /// Sends a question and fetches what `parse` takes from its answer.
    fn ask<T>(
        &mut self,
        question: Message,
        operation: u8,
        parse: impl Fn(&[u8]) -> Option<T>,
    ) -> DeviceResult<T> {
        self.send(question)?;
        for _ in 0..ANSWER_TRIES {
            self.clock.sleep(ANSWER_GAP);
            let link = self.link()?;
            let mut buf = vec![0; link.answer_len];
            buf[0] = wire::ID;
            let n = link.io.get_input_report_within(&mut buf, ANSWER_WAIT)?;
            if let Some(found) = wire::answer(&buf[..n], operation).and_then(&parse) {
                return Ok(found);
            }
        }
        Err(DeviceError::Timeout)
    }

    /// Asks for the screen's state. An error when it is busy: section 4.4 says to write
    /// nothing then.
    fn look(&mut self) -> DeviceResult<()> {
        self.looked = Some(self.clock.now());
        // Until it says otherwise.
        self.busy = true;
        let State { firmware, idle } =
            self.ask(wire::state_question(), wire::STATE, wire::state)?;
        self.firmware = Some(firmware);
        self.info.firmware = Some(firmware.to_string());
        self.busy = !idle;
        if self.busy {
            return Err(DeviceError::Io("the screen is busy".into()));
        }
        Ok(())
    }

    fn look_if_due(&mut self) -> DeviceResult<()> {
        let now = self.clock.now();
        let due = |t| now.saturating_duration_since(t) >= LOOK;
        if self.looked.is_none_or(due) {
            self.look()?;
        }
        Ok(())
    }

    fn page_now(&mut self) -> DeviceResult<Option<Page>> {
        self.ask(wire::page_question(), wire::PAGE, wire::shown)
    }

    /// The page with the slots that are filled in, the first five of them.
    fn wanted(&self) -> Option<Page> {
        let filled = ROLES
            .iter()
            .zip(&self.slots)
            .filter(|(role, slot)| self.has(role.place) && !slot.value.trim().is_empty());
        let places: Vec<usize> = filled.map(|(r, _)| r.place).take(SHOWN_MAX).collect();
        let design = self.design.filter(|_| !places.is_empty())?;
        Some(wire::page(&places, design))
    }

    /// Whether the screen shows this page: then those it got weren't in vain.
    fn shows(&self, want: Page) -> bool {
        let shows = self.page == Some(want);
        if shows {
            unshown().remove(&self.info.id);
        }
        shows
    }

    /// Puts the page the user wants on the screen, unless it is there or this start's
    /// one page went out already.
    fn show_page(&mut self) -> DeviceResult<()> {
        let Some(want) = self.wanted() else {
            return Ok(());
        };
        if self.shows(want) || (self.switched && self.page.is_some()) {
            return Ok(());
        }
        if !self.switched {
            self.look_if_due()?;
            if self.busy {
                return Ok(());
            }
            // Also when it fails: it may have arrived.
            (self.switched, self.page) = (true, None);
            *unshown().entry(self.info.id.clone()).or_default() += 1;
            self.send(wire::show(&want))?;
            self.clock.sleep(PAGE_WAIT);
        }
        self.page = self.page_now()?;
        if self.page.is_none() {
            return Err(DeviceError::Io(
                "the screen doesn't show its page of values".into(),
            ));
        }
        if !self.shows(want) {
            tracing::warn!("{}: it shows other values than told", self.info.name);
        }
        Ok(())
    }

    /// What goes to each place: whole numbers in the value's own unit, 0 for anything
    /// else and without a reading.
    fn values(&self) -> [u16; PLACES] {
        let mut out = [0; PLACES];
        for (role, slot) in ROLES.iter().zip(&self.slots) {
            if !self.has(role.place) {
                continue;
            }
            let m = Measured::parse(&slot.value);
            let value = match role.unit {
                Measure::Celsius => m.temperature(false),
                unit => m.of(unit),
            };
            out[role.place] = value.map_or(0, |v| whole(v, u16::MAX.into()) as u16);
        }
        out
    }
}

impl LcdDevice for NumbersScreen {
    fn info(&self) -> &LcdInfo {
        &self.info
    }

    fn capabilities(&self) -> LcdCapabilities {
        let mut notes = vec![
            "Untested. Quit MSI Center first: it uses the same screen.",
            "Shows the first five values that are filled in. A later change may wait until \
             the screen is turned off and on.",
            "When Candela stops, the page stays, with zeros. MSI Center brings your own page \
             back.",
        ];
        if !self.has(NEWER) {
            notes.push("Its firmware has no CPU load and no GPU temperature.");
        }
        LcdCapabilities {
            hw_monitor: Some(HwMonitorCaps {
                layouts: vec![HwMonitorLayout {
                    id: LAYOUT.into(),
                    name: "Up to five values".into(),
                    slots: ROLES.len() as u8,
                    themes: Vec::new(),
                    default_slots: ROLES
                        .iter()
                        .map(|r| HwSlot::new(r.label, r.first))
                        .collect(),
                }],
                themes: DESIGNS.collect(),
                label_max_bytes: LABEL_MAX,
                value_max_bytes: VALUE_MAX,
                max_update_hz: 3.0,
            }),
            keepalive_ms: Some(KEEPALIVE_MS),
            notes: notes.into_iter().map(String::from).collect(),
            ..LcdCapabilities::default()
        }
    }

    /// Opens the screen, afresh after a sleep, and only asks it things. An error when it
    /// may get no page any more: with its page of values on it goes on with that.
    fn start(&mut self) -> DeviceResult<()> {
        (self.link, self.page, self.design) = (None, None, None);
        self.link = Some((self.opener)()?);
        self.look()?;
        self.page = self.page_now()?;
        let in_vain = unshown().get(&self.info.id).copied().unwrap_or(0);
        self.switched = in_vain >= PAGES_MAX;
        if self.switched && self.page.is_none() {
            return Err(DeviceError::Io(format!(
                "the screen didn't take its page {in_vain} times in a row; turn it off and on to try again"
            )));
        }
        Ok(())
    }

    fn set_mode(&mut self, mode: &LcdMode) -> DeviceResult<()> {
        let design = match mode {
            LcdMode::HardwareMonitor { layout, theme }
                if layout == LAYOUT && DESIGNS.contains(theme) =>
            {
                *theme
            }
            _ => return Err(DeviceError::Unsupported(format!("mode {mode:?}"))),
        };
        self.design = Some(design);
        self.show_page()?;
        self.keepalive()
    }

    fn mode(&self) -> Option<LcdMode> {
        self.design.map(|theme| LcdMode::HardwareMonitor {
            layout: LAYOUT.into(),
            theme,
        })
    }

    /// Keeps the values for the next [`LcdDevice::keepalive`].
    fn set_hw_monitor_slots(&mut self, slots: &[HwSlot]) -> DeviceResult<()> {
        self.slots = slots.to_vec();
        self.show_page()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        if self.page.is_none() || self.design.is_none() {
            return Ok(());
        }
        self.look_if_due()?;
        let now = self.clock.now();
        let early = |t| now.saturating_duration_since(t) < VALUES_GAP;
        if self.busy || self.sent.is_some_and(early) {
            return Ok(());
        }
        self.sent = Some(now);
        self.send(wire::values(&self.values()))
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let ours = self.page.is_some() && self.design.is_some();
        (self.page, self.design) = (None, None);
        let zeros = if ours && !self.busy {
            self.send(wire::values(&[0; PLACES]))
        } else {
            Ok(())
        };
        self.link = None;
        zeros
    }
}

/// Report `01` of 64 bytes out, and one in that holds the longest answer: its length.
fn check_reports(desc: &[u8]) -> Result<usize, String> {
    /// The mark, the operation, the length and 19 bytes of data, after the id.
    const LONGEST: usize = 28;
    let fields = descriptor::parse(desc)?;
    let len = |kind| {
        let ours = fields
            .iter()
            .filter(|f| f.kind == kind && f.report == wire::ID);
        ours.map(|f| f.end().div_ceil(8) as usize + 1).max()
    };
    match (len(Kind::Output), len(Kind::Input)) {
        (Some(wire::LEN), Some(n)) if n >= LONGEST => Ok(n),
        lens => Err(format!(
            "its reports ({lens:?}) aren't a Coreliquid screen's; Candela sends nothing to it"
        )),
    }
}

/// Opens the unit's interface with the screen's reports. Which one that is isn't
/// described (question 13), so all are looked at; nothing is sent to find out.
fn connect(entry: &SupportedLcd, unit: &str) -> DeviceResult<Link> {
    let api = HidApi::new().map_err(|e| DeviceError::Io(format!("USB HID unavailable: {e}")))?;
    let mut why = DeviceError::Disconnected;
    let ours = |i: &&hidapi::DeviceInfo| entry.matches_hid(i) && physical_key(i) == unit;
    for info in api.device_list().filter(ours) {
        match connect_to(&api, info) {
            Ok(link) => return Ok(link),
            Err(e) => why = e,
        }
    }
    Err(why)
}

fn connect_to(api: &HidApi, info: &hidapi::DeviceInfo) -> DeviceResult<Link> {
    let dev = hid_util::open_device(api, info).map_err(|e| open_error(e, HOLDERS))?;
    let mut desc = vec![0; hidapi::MAX_REPORT_DESCRIPTOR_SIZE];
    let n = dev
        .get_report_descriptor(&mut desc)
        .map_err(|e| DeviceError::Io(format!("reading its report descriptor failed: {e}")))?;
    let answer_len = check_reports(&desc[..n]).map_err(DeviceError::Unsupported)?;
    Ok(Link {
        io: Box::new(hid_util::with_input_reports(dev, info)),
        answer_len,
    })
}

/// Lists a matched screen. Nothing is opened or sent before it is started.
pub fn open(info: &hidapi::DeviceInfo, entry: &'static SupportedLcd) -> Box<dyn LcdDevice> {
    // Only the S360's size is known; the page isn't drawn by Candela.
    let (width, height) = if entry.pid == S360 {
        (240, 320)
    } else {
        (0, 0)
    };
    let lcd = LcdInfo {
        id: stable_id(DRIVER, info),
        name: entry.name.into(),
        vendor: entry.vendor.into(),
        driver: DRIVER.into(),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        firmware: None,
        width,
        height,
        shape: LcdShape::Rectangle,
    };
    let unit = physical_key(info);
    let opener = Box::new(move || connect(entry, &unit));
    let clock = Arc::new(SystemClock);
    Box::new(NumbersScreen::new(
        lcd,
        opener,
        newer_firmware(entry),
        clock,
    ))
}

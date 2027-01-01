//! Logitech G devices that speak HID++ 2.0: LIGHTSYNC mice, keyboards, headsets,
//! the G560 speaker and the POWERPLAY mat, on a USB cable or behind a LIGHTSPEED,
//! Unifying or Nano receiver.
//!
//! Written from `docs/protocols/logitech-hidpp.md` alone (Candela's clean-room
//! process: the description's reader read libratbag, Solaar, OpenRGB and
//! Logitech's public documents; this driver's author read none of them). Section
//! numbers in comments are the description's.
//!
//! # Protocol
//!
//! Every request is a long report (`0x11`, 20 bytes) to a device index (`0xFF` on
//! a cable, the slot behind a receiver), a feature index looked up from the
//! device's own feature table, and a function in the high nibble of byte 3 with
//! Candela's software id 0xC in the low one. Receivers also get short register
//! reads (`0x10`, 7 bytes). Replies echo the first four bytes; errors come back as
//! `11 dd FF ii fs code` or, from a receiver, `10 dd 8F ii fs code`.
//!
//! | Lighting | Features | Claim | Colours | Give back |
//! |---|---|---|---|---|
//! | A, zones | 0x8070 | function 8 `01 01` | function 3, steady colour, persistence 0 (RAM) | function 8 `00 00` |
//! | B, clusters | 0x8071 | function 5 `01 01 00`, read back | function 1, offset 16 = `01` (RAM, full power) | function 5 `01 00 00` |
//! | C, per key | 0x8071 + 0x8081 | as B, then every cluster "off" | functions 6, 2 and 1, then frame end `7C 00…` (RAM) | as B |
//!
//! The variant comes from the features the device reports, never from its
//! product id ([`lighting::choose`]). Variant D, the older per-key feature 0x8080
//! of the G810, G910, G512, G610, G410 and G PRO keyboards, is left out: nobody
//! documents whether its commit is saved, so those keyboards aren't listed and a
//! device that has it is driven only for its battery.
//!
//! Nothing is ever saved on the device. The gate in [`protocol::Gate`] lets out
//! the requests of section 6 that this driver uses and nothing else: no write with
//! a persistence byte that stores, no colour without the claim (which matters on
//! 0x8070 versions 0 and 1, whose saving is undocumented), no shutdown, no
//! onboard-mode switch, no register write. The onboard or host mode (0x8100) and
//! the keyboard brightness (0x8040) are read and shown, never changed.
//!
//! # Receivers
//!
//! A receiver is one Candela device; each device paired to it that answers when
//! the receiver is opened is one zone (the POWERPLAY's mouse and mat, slot 7).
//! The receiver's own registers say which slots are paired and whether it sends
//! connection notifications; slots are pinged every 3 s while asleep. Zones are
//! fixed once opened, so a device that was asleep then gets its lighting when the
//! receiver is opened again.
//!
//! The Bolt receiver is another matter: [`bolt`] reads the names and batteries behind
//! it and nothing else, with messages of its own, as its pairing sits in the same
//! registers.
//!
//! # Headsets
//!
//! The headsets of rule H also get their own settings, from
//! `docs/protocols/logitech-headsets.md` (a second description, by another reader;
//! [`audio`] cites its sections): sidetone (0x8300) and the auto power-off timer
//! (0x1F20 version 2 on) as settings the headset keeps (`on_device`, written only
//! when the user changes them, debounced), and the equaliser (0x8310), read and
//! shown, never written: an equaliser write made a PRO X Wireless reboot in a loop.
//!
//! - Before anything is sent, the interface's report descriptor must show the
//!   HID++ collection and nothing of the newer Centurion protocol (section 2 there;
//!   [`crate::logitech_interface`]). A Centurion headset is left to
//!   [`crate::logitech_centurion`], even under a product id listed here.
//! - A headset is always device index 0xFF, on a cable and behind its own receiver.
//! - Behind its receiver a headset can be off while the receiver stays plugged in.
//!   The receiver then answers the headset's features with error 5, and 0x1F20
//!   sends an event when the headset goes off and when it is on again. While it is
//!   off nothing goes to it but a 0x1F20 read now and then, its battery and
//!   settings read as unknown, and a change the user makes waits for it.
//!
//! # Every device is experimental
//!
//! None was tried on real hardware, and the acceptance test of section 7 (own
//! lighting back after Candela stops and a replug) hasn't run on any.

mod audio;
mod bolt;
/// The Bolt receiver waiting for firmware, for the rules' registry
/// ([`crate::rules::NEVER_OPEN`]).
pub(crate) use bolt::UPDATE_PID as BOLT_UPDATE_PID;
mod bus;
mod keys;
mod lighting;
mod protocol;
#[cfg(test)]
mod tests;

use crate::hid_util::{self, HidIo};
use crate::logitech_interface;
use crate::{Opened, SupportedDevice};
use audio::Audio;
use bus::{Bus, Clock, Fail, OFFLINE_AFTER};
use candela_core::device::Battery;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult, Rgb,
    ZoneInfo, ZoneLayout,
};
use candela_core::sleep::{self, SleepLighting, SleepShow};
use hidapi::HidApi;
use lighting::{Control, Painter, Variant, optional};
use protocol::{CORDED, Gate, LONG, feature};
use std::ops::Range;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "logitech_hidpp";

pub use keys::name_of_usage as key_name_of_usage;

pub(crate) const VENDOR_ID: u16 = 0x046D;
/// HID++ collections' usage pages (section 2).
const PAGE_FF00: u16 = 0xFF00;
const PAGE_FF43: u16 = 0xFF43;

const fn entry(
    pid: u16,
    name: &'static str,
    interface: Option<i32>,
    usage_page: u16,
) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "Logitech",
        name,
        vid: VENDOR_ID,
        pid: Some(pid),
        interface,
        usage_page: Some(usage_page),
        // The usage names the report size (long 0x..02, short 0x..01); `open` picks
        // the collections of the matched interface itself.
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// Rule M: corded mice on interface 1, page 0xFF00.
const fn mouse(pid: u16, name: &'static str) -> SupportedDevice {
    entry(pid, name, Some(1), PAGE_FF00)
}

/// Rule M, the models marked "interface 2" (also the G915's cable).
const fn on_interface_2(pid: u16, name: &'static str) -> SupportedDevice {
    entry(pid, name, Some(2), PAGE_FF00)
}

/// Rule K: corded keyboards on interface 1, page 0xFF43.
const fn keyboard(pid: u16, name: &'static str) -> SupportedDevice {
    entry(pid, name, Some(1), PAGE_FF43)
}

/// Rule H: headsets on interface 3, page 0xFF43.
const fn headset(pid: u16, name: &'static str) -> SupportedDevice {
    entry(pid, name, Some(3), PAGE_FF43)
}

/// Whether `entry` is a headset's (rule H): its interface is checked and its
/// settings are offered.
fn is_headset(entry: &SupportedDevice) -> bool {
    entry.interface == Some(3) && entry.usage_page == Some(PAGE_FF43)
}

/// Rule R: receivers on interface 2, page 0xFF00.
const fn receiver(pid: u16, name: &'static str) -> SupportedDevice {
    entry(pid, name, Some(2), PAGE_FF00)
}

/// Rule R for nano receivers: interface 1.
const fn nano(pid: u16, name: &'static str) -> SupportedDevice {
    entry(pid, name, Some(1), PAGE_FF00)
}

/// Devices handled by this driver (section 2), all experimental. Section 16's ids
/// are the maker's, but which lighting feature each device has isn't stated there:
/// the driver looks its features up on the device before anything is claimed or lit,
/// and one with none of them, or with 0x8080 alone, stays unlit. Left out: the
/// 0x8080 keyboards (variant D), the corded G502 X (c099, nothing Candela uses),
/// and what section 2 puts out of scope. The Bolt receiver is [`bolt`]'s.
///
/// The headsets after the G935 come from section 2 of `logitech-headsets.md`. Its
/// G43x row gives no interface ("H expected", a guess): the descriptor check at
/// open keeps a wrong guess from sending anything. Its two "PRO X 2" ids aren't
/// headsets (section 16 there): 0afc is the Yeti GX microphone, 0afb isn't known. Its Centurion headsets and its out-of-scope ones (G930,
/// G435, ASTRO A50, Zone Wired, Zone 750) aren't listed.
pub const SUPPORTED: &[SupportedDevice] = &[
    mouse(0xC084, "G102 / G203 Prodigy"),
    mouse(0xC092, "G102 / G203 LIGHTSYNC"),
    mouse(0xC09D, "G102 / G203 LIGHTSYNC"),
    mouse(0xC080, "G303 Daedalus Apex"),
    mouse(0xC097, "G303 Shroud Edition"),
    mouse(0xC083, "G403 Prodigy"),
    mouse(0xC08F, "G403 HERO"),
    mouse(0xC082, "G403 Prodigy Wireless (cable)"),
    mouse(0xC332, "G502 Proteus Spectrum"),
    mouse(0xC08B, "G502 HERO"),
    mouse(0xC08D, "G502 LIGHTSPEED (cable)"),
    mouse(0xC095, "G502 X PLUS (cable)"),
    mouse(0xC098, "G502 X LIGHTSPEED (cable)"),
    mouse(0xC087, "G703 LIGHTSPEED (cable)"),
    mouse(0xC090, "G703 HERO (cable)"),
    mouse(0xC081, "G900 Chaos Spectrum (cable)"),
    mouse(0xC086, "G903 LIGHTSPEED (cable)"),
    on_interface_2(0xC091, "G903 HERO (cable)"),
    mouse(0xC085, "G PRO"),
    mouse(0xC08C, "G PRO HERO"),
    on_interface_2(0xC088, "G PRO Wireless (cable)"),
    mouse(0xC094, "PRO X SUPERLIGHT (cable)"),
    mouse(0xC09B, "PRO X SUPERLIGHT 2 (cable)"),
    mouse(0xC096, "G705 (cable)"),
    // Section 16.2.
    mouse(0xC09E, "G502 X PLUS Millennium Falcon Edition (cable)"),
    mouse(0xC09A, "PRO 2 LIGHTSPEED (cable)"),
    mouse(0xC0A4, "G305 X SUPERLIGHT (cable)"),
    mouse(0xC07E, "G402"),
    mouse(0xC07F, "G302"),
    mouse(0xC07D, "G502 Proteus Core"),
    keyboard(0xC336, "G213 Prodigy"),
    keyboard(0xC33A, "G413"),
    keyboard(0xC232, "G813"),
    keyboard(0xC33F, "G815"),
    on_interface_2(0xC33E, "G915 (cable)"),
    on_interface_2(0xC343, "G915 TKL (cable)"),
    keyboard(0xC359, "G915 X"),
    keyboard(0xC35B, "PRO X TKL RAPID"),
    keyboard(0xC355, "G515 LIGHTSPEED TKL (cable)"),
    // Section 16.1. Its boards with a wireless twin have two entries: which of the
    // two interfaces they answer on isn't known (section 16.5).
    keyboard(0xC358, "G515 TKL"),
    keyboard(0xC363, "G515 RAPID TKL"),
    keyboard(0xC35F, "G512 X 75"),
    keyboard(0xC360, "G512 X 98"),
    keyboard(0xC361, "G316 X"),
    keyboard(0xC36B, "G316 X 98"),
    keyboard(0xC366, "G316"),
    keyboard(0xC348, "G713"),
    keyboard(0xC32D, "G310"),
    keyboard(0xC351, "PRO X 60 (cable)"),
    on_interface_2(0xC351, "PRO X 60 (cable)"),
    keyboard(0xC352, "PRO X TKL LIGHTSPEED (cable)"),
    on_interface_2(0xC352, "PRO X TKL LIGHTSPEED (cable)"),
    keyboard(0xC356, "G915 X LIGHTSPEED (cable)"),
    on_interface_2(0xC356, "G915 X LIGHTSPEED (cable)"),
    keyboard(0xC357, "G915 X LIGHTSPEED TKL (cable)"),
    on_interface_2(0xC357, "G915 X LIGHTSPEED TKL (cable)"),
    keyboard(0xC347, "G715 (cable)"),
    on_interface_2(0xC347, "G715 (cable)"),
    headset(0x0A5C, "G633"),
    headset(0x0A89, "G635"),
    headset(0x0AB5, "G733"),
    headset(0x0AB6, "G733"),
    headset(0x0AFE, "G733"),
    headset(0x0B1F, "G733"),
    headset(0x0A5B, "G933"),
    headset(0x0A87, "G935"),
    headset(0x0A66, "G533"),
    headset(0x0AC4, "G535"),
    headset(0x0AA7, "G PRO headset"),
    headset(0x0AAA, "PRO X headset"),
    headset(0x0ABA, "PRO X Wireless"),
    headset(0x0A9B, "G431"),
    headset(0x0A9C, "G432"),
    headset(0x0A6D, "G433"),
    // Rule K's page; no source gives the interface number.
    entry(0x0A78, "G560", None, PAGE_FF43),
    receiver(0xC539, "LIGHTSPEED receiver"),
    receiver(0xC53A, "POWERPLAY receiver"),
    receiver(0xC53D, "LIGHTSPEED receiver"),
    receiver(0xC53F, "LIGHTSPEED receiver"),
    receiver(0xC541, "LIGHTSPEED receiver"),
    receiver(0xC543, "LIGHTSPEED receiver"),
    receiver(0xC545, "LIGHTSPEED receiver"),
    receiver(0xC547, "LIGHTSPEED receiver"),
    receiver(0xC54D, "LIGHTSPEED receiver"),
    receiver(0xC52B, "Unifying receiver"),
    receiver(0xC532, "Unifying receiver"),
    receiver(bolt::PID, "Bolt receiver"),
    nano(0xC52F, "Nano receiver"),
    nano(0xC534, "Nano receiver"),
    nano(0xC535, "Nano receiver"),
];

/// What Candela does with an entry, for the lists of supported devices
/// ([`crate::listed`]): of the Bolt receiver, the batteries behind it ([`bolt`]),
/// no lighting.
pub(crate) fn driven(pid: u16) -> crate::listing::Driven {
    if pid == bolt::PID {
        crate::listing::Driven::Only(&[crate::Control::Readings])
    } else {
        crate::listing::Driven::All
    }
}

/// Receivers, and the slots whose pairing records are read: up to 6, and 7 on the
/// POWERPLAY's (its mat), as section 7 says, also on receivers that section 3
/// gives one or two slots; an empty slot answers with an error (open question
/// 30). Unknown receivers in c500 to c5ff aren't opened: Candela's device table
/// lists product ids (open question 31).
const RECEIVERS: &[(u16, u8)] = &[
    (0xC539, 6),
    (0xC53A, 7),
    (0xC53D, 6),
    (0xC53F, 6),
    (0xC541, 6),
    (0xC543, 6),
    (0xC545, 6),
    (0xC547, 6),
    (0xC54D, 6),
    (0xC52B, 6),
    (0xC532, 6),
    (0xC52F, 6),
    (0xC534, 6),
    (0xC535, 6),
];
const POWERPLAY: u16 = 0xC53A;
const MAT_SLOT: u8 = 7;

/// How often the service calls in when no frame comes: the 5 s control check, the
/// 3 s pings of sleeping devices and the battery reads run from these calls.
const TICK: Duration = Duration::from_secs(1);
/// Pings of a sleeping device.
const PING_ASLEEP: Duration = Duration::from_secs(3);
/// Battery reads, besides the battery events.
const BATTERY_EVERY: Duration = Duration::from_secs(60);
/// Frame rates (section 8): zone devices on a cable, per-key on a cable, anything
/// through a receiver (each write costs the device battery).
const FPS_ZONES: f32 = 30.0;
const FPS_KEYS_CORDED: f32 = 20.0;
const FPS_RECEIVER: f32 = 15.0;
/// Longest device name read (0x0005).
const NAME_MAX: usize = 64;
/// How often 0x1F20 is read while a headset is off, in case its "on" event went
/// missing (Candela's choice; the description relies on the event).
const OFF_CHECK: Duration = Duration::from_secs(60);

/// What `set_option` says while the headset is off or out of range: the change is
/// kept and goes out when it is back (the project lead's rule).
const AWAY: &str = "The headset is off or out of range: Candela sends this when it is back";
/// And while Candela doesn't drive the headset (paused): nothing goes out then.
const PAUSED: &str =
    "Candela doesn't drive this headset now (paused): it sends this when it drives it again";
/// The open note of a headset a rule opened ([`Meta::settings`] off).
const NOTE_RULE: &str = "Opened by a device rule: Candela offers and changes none of its settings.";
/// What `set_option` answers on a headset a rule opened.
const RULE_NO_SETTINGS: &str = "A device rule opened this device: Candela changes none of its settings";

/// Windows' Dynamic Lighting drives LIGHTSYNC devices through a virtual LampArray
/// (sections 1 and 12).
const DYNAMIC_LIGHTING: &str = "Windows Dynamic Lighting also drives Logitech LIGHTSYNC devices \
     (Settings, Personalization, Dynamic Lighting): turn it off for this device, or the two \
     overwrite each other's colours.";

/// Feature indexes and versions found on one device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Features(Vec<(u16, u8, u8)>);

impl Features {
    fn add(&mut self, number: u16, index: u8, version: u8) {
        self.0.push((number, index, version));
    }

    /// Where feature `number` sits.
    fn index(&self, number: u16) -> Option<u8> {
        self.0.iter().find(|f| f.0 == number).map(|f| f.1)
    }

    /// Where feature `number` sits, and its version.
    fn get(&self, number: u16) -> Option<(u8, u8)> {
        self.0.iter().find(|f| f.0 == number).map(|f| (f.1, f.2))
    }

    /// The feature at `index`, for events.
    fn number(&self, index: u8) -> Option<u16> {
        self.0.iter().find(|f| f.1 == index).map(|f| f.0)
    }

    /// The battery feature to read: the first present of 0x1004, 0x1000, 0x1001
    /// and 0x1F20 (section 10), with its index.
    fn battery(&self) -> Option<(u16, u8)> {
        feature::BATTERIES
            .iter()
            .find_map(|&n| Some((n, self.index(n)?)))
    }
}

/// Looks up every feature Candela uses on `dev` (section 7, step 5), and on a
/// headset its audio features (`logitech-headsets.md`, section 7, "Open", step 3).
fn look_up<I: HidIo>(bus: &mut Bus<I>, dev: u8, headset: bool) -> Result<Features, Fail> {
    let mut f = Features::default();
    let audio: &[u16] = if headset { &feature::AUDIO_LOOKUP } else { &[] };
    for &number in feature::LOOKUP.iter().chain(audio) {
        if let Some((index, version)) = bus.find(dev, number)? {
            f.add(number, index, version);
        }
    }
    Ok(f)
}

/// Whether a device answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Link {
    Awake,
    /// Asleep, off or out of range: pinged again at `next_ping`.
    Asleep {
        next_ping: Instant,
    },
    /// Unpaired, or not a HID++ 2.0 device: left alone.
    Gone,
    /// A headset behind its receiver that is off or out of range: nothing goes to
    /// it but a 0x1F20 read at `next_check`, until 0x1F20 says it is on.
    Off {
        next_check: Instant,
    },
}

/// One HID++ 2.0 device: the corded device itself, or one slot of a receiver.
struct Member {
    dev: u8,
    /// Its receiver slot.
    slot: Option<u8>,
    name: String,
    kind: DeviceKind,
    /// 0x0005's kind code (14: speaker).
    kind_code: Option<u8>,
    /// 0x0003's unit id: the same device on its cable and in its receiver slot.
    unit: Option<u32>,
    firmware: Option<String>,
    serial: Option<String>,
    features: Features,
    variant: Variant,
    painter: Option<Painter>,
    battery: Option<Battery>,
    battery_due: Option<Instant>,
    /// 0x8100: 1 onboard profiles, 2 host mode.
    onboard: Option<u8>,
    /// 0x8040: current and maximum brightness.
    brightness: Option<(u16, u16)>,
    link: Link,
    /// Its LEDs in the frame.
    leds: Range<usize>,
    /// Asleep when the receiver was opened: it has no zone.
    late: bool,
    /// Driven through its other connection (see [`take_unit`]).
    elsewhere: bool,
    /// A headset's own settings (rule H interfaces only).
    audio: Option<Audio>,
    /// A headset that was off when it was opened: it has no lighting zone.
    off_at_open: bool,
}

impl Member {
    fn new(dev: u8, slot: Option<u8>, name: String, kind: DeviceKind) -> Self {
        Self {
            dev,
            slot,
            name,
            kind,
            kind_code: None,
            unit: None,
            firmware: None,
            serial: None,
            features: Features::default(),
            variant: Variant::Unlit,
            painter: None,
            battery: None,
            battery_due: None,
            onboard: None,
            brightness: None,
            link: Link::Awake,
            leds: 0..0,
            late: false,
            elsewhere: false,
            audio: None,
            off_at_open: false,
        }
    }

    /// A headset whose 0x1F20 says whether it is on (`logitech-headsets.md`,
    /// sections 3 and 7).
    fn watches_power(&self) -> bool {
        self.audio.is_some() && self.features.index(feature::HEADSET_BATTERY).is_some()
    }

    /// The headset is off or out of range: its battery and settings are unknown,
    /// and nothing goes to it until 0x1F20 says it is on (section 7 there,
    /// "Headset switched off"). Its lighting claim, if held, is taken again then.
    fn switch_off(&mut self, now: Instant) {
        if self.link == Link::Gone {
            return;
        }
        if !matches!(self.link, Link::Off { .. }) {
            tracing::info!("{}: the headset is off or out of range", self.name);
        }
        self.link = Link::Off {
            next_check: now + OFF_CHECK,
        };
        self.battery = None;
        if let Some(a) = self.audio.as_mut() {
            a.off();
        }
    }

    /// Reads what Candela uses from an awake device (section 7, steps 5 to 8), and
    /// a headset's settings.
    fn examine<I: HidIo>(bus: &mut Bus<I>, mut m: Member) -> Result<Member, Fail> {
        let dev = m.dev;
        m.features = look_up(bus, dev, m.audio.is_some())?;
        if let Some(a) = m.audio.as_mut() {
            a.found(&m.features);
        }
        // A headset's battery as 0x1F20 reports it, read first.
        let mut power = None;
        if let Some(index) = m.features.index(feature::HEADSET_BATTERY)
            && m.watches_power()
        {
            // `logitech-headsets.md`, section 7, "Open", step 4: a headset that is
            // off gets null settings, and nothing more is read until it is on.
            match read_power(bus, index) {
                Ok(Some(b)) => power = Some(b),
                Ok(None) | Err(Fail::Error2(5) | Fail::Timeout) => {
                    m.off_at_open = true;
                    m.switch_off(bus.clock.now());
                    return Ok(m);
                }
                Err(e) => return Err(e),
            }
        }
        if let Some(index) = m.features.index(feature::NAME) {
            if let Some(name) = read_name(bus, dev, index)? {
                m.name = name;
            }
            let kind = optional(bus.request(&protocol::request(dev, index, 2, &[])))?;
            if let Some(code) = kind.map(|r| r[4]) {
                m.kind_code = Some(code);
                m.kind = kind_of(code).unwrap_or(m.kind);
            }
        }
        if let Some(index) = m.features.index(feature::IDENTITY) {
            m.read_identity(bus, index)?;
        }
        m.variant = lighting::choose(&m.features);
        let desc = lighting::describe(bus, dev, &m.features, m.variant)?;
        m.painter = Painter::new(desc, dev, &m.features);
        m.battery = match (power, m.features.battery()) {
            (Some(b), Some((feature::HEADSET_BATTERY, _))) => Some(b),
            _ => read_battery(bus, dev, &m.features)?,
        };
        m.battery_due = Some(bus.clock.now() + BATTERY_EVERY);
        if let Some(index) = m.features.index(feature::ONBOARD) {
            let r = optional(bus.request(&protocol::request(dev, index, 2, &[])))?;
            m.onboard = r.map(|r| r[4]);
        }
        if let Some(index) = m.features.index(feature::BRIGHTNESS) {
            let max = optional(bus.request(&protocol::request(dev, index, 0, &[])))?;
            let now = optional(bus.request(&protocol::request(dev, index, 1, &[])))?;
            if let (Some(max), Some(now)) = (max, now) {
                m.brightness = Some((protocol::be16(&now, 4), protocol::be16(&max, 4)));
            }
        }
        let watched = m.watches_power();
        if let Some(p) = m.painter.as_mut() {
            p.off_aware = watched;
        }
        if let Some(a) = m.audio.as_mut() {
            match a.read(bus) {
                Ok(()) => {}
                Err(Fail::Error2(5) | Fail::Timeout) if watched => {
                    m.switch_off(bus.clock.now());
                }
                Err(e) => return Err(e),
            }
        }
        Ok(m)
    }

    /// 0x0003: unit id, main firmware and serial number.
    fn read_identity<I: HidIo>(&mut self, bus: &mut Bus<I>, index: u8) -> Result<(), Fail> {
        let dev = self.dev;
        let Some(r) = optional(bus.request(&protocol::request(dev, index, 0, &[])))? else {
            return Ok(());
        };
        let unit = u32::from_be_bytes([r[5], r[6], r[7], r[8]]);
        self.unit = (unit != 0).then_some(unit);
        for entity in 0..r[4].min(8) {
            let q = protocol::request(dev, index, 1, &[entity]);
            if let Some(fw) = optional(bus.request(&q))?.and_then(|f| protocol::firmware(&f)) {
                self.firmware = Some(fw);
                break;
            }
        }
        if r[18] & 0x01 != 0
            && let Some(s) = optional(bus.request(&protocol::request(dev, index, 2, &[])))?
        {
            let serial = protocol::text(&s[4..16]);
            self.serial = (!serial.is_empty()).then_some(serial);
        }
        Ok(())
    }

    /// Asleep, off or out of range: nothing goes to it but a ping every 3 s; a
    /// headset that tells when it is on waits for that instead.
    fn sleep(&mut self, now: Instant) {
        if self.watches_power() {
            self.switch_off(now);
            return;
        }
        if self.link == Link::Awake {
            tracing::info!("{}: asleep or out of reach", self.name);
        }
        if self.link != Link::Gone {
            self.link = Link::Asleep {
                next_ping: now + PING_ASLEEP,
            };
        }
    }

    /// Unpaired or not HID++ 2.0: left alone from now on.
    fn gone(&mut self, gate: &mut Gate) {
        tracing::info!("{}: gone", self.name);
        self.link = Link::Gone;
        gate.forget(self.dev);
        if let Some(p) = self.painter.as_mut() {
            p.control = Control::Released;
        }
    }
}

/// 0x0005: the name, in parts of 16 characters.
fn read_name<I: HidIo>(bus: &mut Bus<I>, dev: u8, index: u8) -> Result<Option<String>, Fail> {
    let Some(r) = optional(bus.request(&protocol::request(dev, index, 0, &[])))? else {
        return Ok(None);
    };
    let len = usize::from(r[4]).min(NAME_MAX);
    let mut bytes = Vec::with_capacity(len);
    while bytes.len() < len {
        let q = protocol::request(dev, index, 1, &[bytes.len() as u8]);
        let Some(part) = optional(bus.request(&q))? else {
            break;
        };
        let take = (len - bytes.len()).min(16);
        bytes.extend_from_slice(&part[4..4 + take]);
    }
    let name = protocol::text(&bytes).trim().to_string();
    Ok((!name.is_empty()).then_some(name))
}

/// The battery as the device's battery feature reports it (section 10).
fn read_battery<I: HidIo>(
    bus: &mut Bus<I>,
    dev: u8,
    f: &Features,
) -> Result<Option<Battery>, Fail> {
    let Some((number, index)) = f.battery() else {
        return Ok(None);
    };
    let function = if number == feature::BATTERY_UNIFIED {
        1
    } else {
        0
    };
    let Some(r) = optional(bus.request(&protocol::request(dev, index, function, &[])))? else {
        return Ok(None);
    };
    Ok(match number {
        feature::BATTERY_UNIFIED => Some(protocol::battery_unified(&r)),
        feature::BATTERY_LEVEL => protocol::battery_level(&r),
        feature::BATTERY_VOLTAGE => Some(protocol::battery_voltage(&r)),
        _ => protocol::headset_battery(&r),
    })
}

/// 0x1F20 function 0 on a headset: its battery while it is on, `None` when the
/// reading isn't valid (the headset is off; `logitech-headsets.md`, section 4.4).
/// Error 5 means off as well, and goes to the caller.
fn read_power<I: HidIo>(bus: &mut Bus<I>, index: u8) -> Result<Option<Battery>, Fail> {
    let r = bus.request(&protocol::request(CORDED, index, 0, &[]))?;
    Ok(protocol::headset_battery(&r))
}

/// 0x0005's kind codes (section 4.4).
fn kind_of(code: u8) -> Option<DeviceKind> {
    match code {
        0 => Some(DeviceKind::Keyboard),
        3 | 4 => Some(DeviceKind::Mouse),
        8 => Some(DeviceKind::Headset),
        _ => None,
    }
}

/// A receiver pairing record's kind (section 4.10).
fn paired_kind(code: u8) -> DeviceKind {
    match code {
        1 | 3 => DeviceKind::Keyboard,
        2 | 8 | 9 => DeviceKind::Mouse,
        _ => DeviceKind::Other,
    }
}

/// Unit ids whose lighting an open device drives, with that device's token. A
/// wireless device on its charging cable shows up twice, on the cable and in its
/// receiver slot (section 7, step 6); only one of the two drives it.
static DRIVEN: Mutex<Vec<(u32, u64)>> = Mutex::new(Vec::new());
static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

/// Takes unit `unit` for `owner`; `false` when another device drives it.
fn take_unit(unit: u32, owner: u64) -> bool {
    let mut driven = DRIVEN.lock().unwrap_or_else(|e| e.into_inner());
    match driven.iter().find(|(u, _)| *u == unit) {
        Some(&(_, o)) => o == owner,
        None => {
            driven.push((unit, owner));
            true
        }
    }
}

/// Lets go of every unit `owner` took.
fn free_units(owner: u64) {
    DRIVEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(_, o)| *o != owner);
}

/// Facts about the opened interface, gathered by [`open`].
struct Meta {
    id: String,
    location: String,
    serial: Option<String>,
    pid: u16,
    name: &'static str,
    /// Opened through a headset's entry (rule H).
    headset: bool,
    /// Whether a headset's settings are offered and written: not on a device a
    /// rule opened ([`own_ids`]), a variant nobody checked.
    settings: bool,
}

/// A Logitech HID++ 2.0 device, or a receiver with the devices paired to it.
struct Logitech<I: HidIo> {
    bus: Bus<I>,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    members: Vec<Member>,
    fps: f32,
    started: bool,
    /// This device's token for [`take_unit`].
    owner: u64,
    /// What the open left alone, and why.
    open_notes: Vec<String>,
    /// A headset's settings are offered and written ([`Meta::settings`]).
    settings: bool,
}

impl<I: HidIo> Logitech<I> {
    /// A corded device (section 7, "Open"): a ping at index 0xFF, at 1 when nothing
    /// answers there (open question 7), then its features. A headset is only ever
    /// at 0xFF (`logitech-headsets.md`, section 3).
    fn corded(mut bus: Bus<I>, meta: Meta) -> Result<Self, String> {
        let dev = match bus.ping(CORDED) {
            Ok(_) => CORDED,
            Err(Fail::Timeout | Fail::Error2(5)) if meta.headset => {
                return Err(
                    "the headset doesn't answer: a wireless one may be off or out of range. \
                     Switch it on, then look for devices again"
                        .into(),
                );
            }
            Err(Fail::Timeout) => match bus.ping(1) {
                Ok(_) => 1,
                Err(e) => return Err(format!("no HID++ 2.0 answer at index 0xFF or 1 ({e})")),
            },
            Err(Fail::Error1(1)) => {
                return Err("a HID++ 1.0 device, which this driver doesn't drive".into());
            }
            Err(e) => return Err(format!("no HID++ 2.0 answer ({e})")),
        };
        let kind = if meta.headset {
            DeviceKind::Headset
        } else {
            DeviceKind::Other
        };
        let mut member = Member::new(dev, None, meta.name.to_string(), kind);
        if meta.headset {
            member.audio = Some(Audio::new(meta.pid));
        }
        let member =
            Member::examine(&mut bus, member).map_err(|e| format!("reading the device: {e}"))?;
        let settings = member.audio.as_ref().is_some_and(Audio::any);
        if member.painter.is_none() && member.features.battery().is_none() && !settings {
            return Err(match member.variant {
                Variant::OldPerKey => {
                    "its per-key lighting (feature 0x8080) isn't supported yet, and it has no battery".into()
                }
                _ => "it reports no lighting, battery or headset feature Candela uses".into(),
            });
        }
        Ok(Self::assemble(bus, meta, vec![member], None, Vec::new()))
    }

    /// A receiver (section 7, "Open"): its connection state and notification flag,
    /// the pairing record of each slot, a ping to each paired one, and the features
    /// of those that answer.
    fn receiver(mut bus: Bus<I>, meta: Meta, slots: u8) -> Result<Self, String> {
        let connected = bus.request(&protocol::read_register(protocol::REG_CONNECTIONS));
        let flags = bus.request(&protocol::read_register(protocol::REG_NOTIFICATIONS));
        for r in [&connected, &flags] {
            if let Err(Fail::Io(e)) = r {
                return Err(e.to_string());
            }
        }
        if connected.is_err() && flags.is_err() {
            return Err("the receiver doesn't answer its registers".into());
        }
        let notifications = flags.as_ref().is_ok_and(|r| r[5] & 0x01 != 0);
        let mut paired = Vec::new();
        for slot in 1..=slots {
            let q = protocol::read_long_register(
                protocol::REG_PAIRING,
                protocol::PAIRING_RECORD + slot - 1,
            );
            match bus.request(&q) {
                Ok(r) => paired.extend(protocol::pairing(&r).map(|p| (slot, p))),
                Err(Fail::Io(e)) => return Err(e.to_string()),
                // No record: an empty slot. The POWERPLAY's mat is only pinged
                // when slot 7 has one (open question 30).
                Err(_) => {}
            }
        }
        let mut members = Vec::new();
        let mut notes = Vec::new();
        for (slot, p) in paired {
            let mat = meta.pid == POWERPLAY && slot == MAT_SLOT;
            let kind = if mat {
                DeviceKind::Mousepad
            } else {
                paired_kind(p.kind)
            };
            let name = if mat {
                "POWERPLAY".to_string()
            } else {
                format!("Logitech device {:04x}", p.wireless_id)
            };
            let member = Member::new(slot, Some(slot), name, kind);
            match bus.ping(slot) {
                Ok(_) => match Member::examine(&mut bus, member) {
                    Ok(mut m) => {
                        if mat {
                            m.kind = DeviceKind::Mousepad;
                        }
                        members.push(m);
                    }
                    Err(Fail::Io(e)) => return Err(e.to_string()),
                    Err(e) => {
                        tracing::info!(
                            "{}: slot {slot} stopped answering while being read: {e}",
                            meta.name
                        );
                        let mut m =
                            Member::new(slot, Some(slot), format!("Device in slot {slot}"), kind);
                        m.late = true;
                        m.sleep(bus.clock.now());
                        members.push(m);
                    }
                },
                Err(Fail::Error1(1)) => notes.push(format!(
                    "The device in slot {slot} speaks HID++ 1.0, which this driver doesn't drive."
                )),
                Err(Fail::Error1(8)) => {}
                Err(Fail::Io(e)) => return Err(e.to_string()),
                Err(_) => {
                    let mut m = member;
                    m.late = true;
                    m.sleep(bus.clock.now());
                    members.push(m);
                }
            }
        }
        let usable = |m: &Member| {
            m.link == Link::Awake && (m.painter.is_some() || m.features.battery().is_some())
        };
        if !members.iter().any(usable) {
            return Err(if members.is_empty() {
                "no HID++ 2.0 device is paired to the receiver".into()
            } else if members.iter().all(|m| m.late) {
                "the devices paired to the receiver are asleep or off: wake one and look for devices again".into()
            } else {
                "no device behind the receiver has a lighting or battery feature Candela uses"
                    .into()
            });
        }
        Ok(Self::assemble(
            bus,
            meta,
            members,
            Some(notifications),
            notes,
        ))
    }

    /// The Candela device: one zone per awake member with lighting.
    fn assemble(
        bus: Bus<I>,
        meta: Meta,
        mut members: Vec<Member>,
        notifications: Option<bool>,
        mut open_notes: Vec<String>,
    ) -> Self {
        if !meta.settings && members.iter().any(|m| m.audio.is_some()) {
            open_notes.push(NOTE_RULE.into());
        }
        let lit: Vec<usize> = (0..members.len())
            .filter(|&i| members[i].link == Link::Awake && members[i].painter.is_some())
            .collect();
        let mut zones = Vec::new();
        let mut at = 0;
        let mut fps = if notifications.is_some() { FPS_RECEIVER } else { FPS_ZONES };
        for (k, &i) in lit.iter().enumerate() {
            let m = &mut members[i];
            let Some(p) = m.painter.as_ref() else {
                continue;
            };
            let (names, places, default) = match p.desc.variant {
                Variant::PerKey { .. } if m.kind == DeviceKind::Keyboard => {
                    let (n, pl) = keys::keyboard(&p.desc.keys);
                    (n, pl, "Keys")
                }
                Variant::PerKey { .. } => {
                    let (n, pl) = keys::mouse(&p.desc.keys);
                    (n, pl, "LEDs")
                }
                _ => {
                    let locations: Vec<u16> = p
                        .desc
                        .spots
                        .iter()
                        .filter(|s| s.lit())
                        .map(|s| s.location)
                        .collect();
                    let (n, pl) = keys::spots(&locations, m.kind_code == Some(14));
                    (n, pl, "Lighting")
                }
            };
            if matches!(p.desc.variant, Variant::PerKey { .. }) {
                fps = fps.min(FPS_KEYS_CORDED);
            }
            let count = p.leds();
            let layout = if count == 1 {
                ZoneLayout::Single
            } else {
                ZoneLayout::Points { points: places }
            };
            let name = if lit.len() == 1 {
                default.to_string()
            } else {
                m.name.clone()
            };
            let mut zone = ZoneInfo::new(name, count, layout);
            zone.led_names = names;
            if lit.len() > 1 {
                let w = 1.0 / lit.len() as f32;
                zone = zone.with_rect([k as f32 * w, 0.0, w, 1.0]);
            }
            m.leds = at..at + count;
            at += count;
            zones.push(zone);
        }
        let awake: Vec<&Member> = members.iter().filter(|m| m.link == Link::Awake).collect();
        let single = match awake.as_slice() {
            [m] => Some(*m),
            // A headset that was off when it was opened.
            [] if members.len() == 1 => members.first(),
            _ => None,
        };
        let (name, kind) = match single {
            Some(m) => (m.name.clone(), m.kind),
            None => {
                let names: Vec<&str> = awake.iter().map(|m| m.name.as_str()).collect();
                let kind = lit.first().map_or(DeviceKind::Other, |&i| members[i].kind);
                (format!("{} ({})", meta.name, names.join(", ")), kind)
            }
        };
        let corded = notifications.is_none();
        let info = DeviceInfo {
            id: meta.id,
            name,
            vendor: "Logitech".into(),
            kind,
            driver: DRIVER.into(),
            location: meta.location,
            serial: if corded {
                members
                    .first()
                    .and_then(|m| m.serial.clone())
                    .or(meta.serial)
            } else {
                meta.serial
            },
            firmware: if corded {
                members.first().and_then(|m| m.firmware.clone())
            } else {
                None
            },
            product: None,
        };
        Self {
            bus,
            info,
            zones,
            members,
            fps,
            started: false,
            owner: NEXT_OWNER.fetch_add(1, Ordering::Relaxed),
            open_notes,
            settings: meta.settings,
        }
    }

    fn member_at(&self, dev: u8) -> Option<usize> {
        self.members.iter().position(|m| m.dev == dev)
    }

    /// Takes the lighting of member `i`, unless its other connection drives it.
    fn claim(&mut self, i: usize) -> DeviceResult<()> {
        let m = &mut self.members[i];
        if m.link != Link::Awake {
            return Ok(());
        }
        let Some(p) = m.painter.as_mut() else {
            return Ok(());
        };
        if p.control == Control::Held {
            return Ok(());
        }
        p.reset();
        m.elsewhere = m.unit.is_some_and(|unit| !take_unit(unit, self.owner));
        if m.elsewhere {
            return Ok(());
        }
        match p.claim(&mut self.bus) {
            Ok(true) => Ok(()),
            Ok(false) => {
                tracing::warn!(
                    "{}: refused software control; its own lighting is left alone",
                    m.name
                );
                Ok(())
            }
            Err(f) => self.trouble(i, f),
        }
    }

    /// What a failed request says about member `i` (sections 5 and 7).
    fn trouble(&mut self, i: usize, f: Fail) -> DeviceResult<()> {
        let now = self.bus.clock.now();
        let misses = self.bus.misses(self.members[i].dev);
        let m = &mut self.members[i];
        if m.watches_power() && matches!(f, Fail::Error2(5) | Fail::Timeout) {
            // A headset behind its receiver: error 5 is the receiver answering for
            // a headset that is off, and a request without an answer after its
            // retry is two timeouts in a row (`logitech-headsets.md`, section 5).
            m.switch_off(now);
            return Ok(());
        }
        match f {
            Fail::Io(e) => return Err(e),
            Fail::Error1(9 | 4) | Fail::Asleep => m.sleep(now),
            Fail::Timeout if misses >= OFFLINE_AFTER => m.sleep(now),
            Fail::Error1(8 | 1) => m.gone(&mut self.bus.gate),
            // A stale index: look everything up again.
            Fail::Error2(6) => return self.wake(i),
            other => tracing::debug!("{}: {other}", m.name),
        }
        Ok(())
    }

    /// A lighting request of member `i` failed. Error 5 on a headset behind its
    /// receiver means a lost claim or a headset that went off: 0x1F20 tells which
    /// (`logitech-headsets.md`, section 5).
    fn lighting_trouble(&mut self, i: usize, f: Fail) -> DeviceResult<()> {
        let m = &self.members[i];
        let Some(index) = m.features.index(feature::HEADSET_BATTERY) else {
            return self.trouble(i, f);
        };
        if !matches!(f, Fail::Error2(5)) || !m.watches_power() {
            return self.trouble(i, f);
        }
        match read_power(&mut self.bus, index) {
            Ok(Some(b)) => {
                let m = &mut self.members[i];
                m.battery = Some(b);
                // On: another program took the lighting.
                match m.painter.as_mut().map(|p| p.lost(&mut self.bus)) {
                    Some(Err(f)) => self.trouble(i, f),
                    _ => Ok(()),
                }
            }
            Ok(None) => {
                let now = self.bus.clock.now();
                self.members[i].switch_off(now);
                Ok(())
            }
            Err(f) => self.trouble(i, f),
        }
    }

    /// Member `i` is back, or its indexes are stale: look the features up again,
    /// and take its lighting again when Candela runs it (section 7, "Device comes
    /// back"). A headset's settings are read again (`logitech-headsets.md`, section
    /// 7, "Headset comes back"); they aren't sent again on Candela's own.
    fn wake(&mut self, i: usize) -> DeviceResult<()> {
        let now = self.bus.clock.now();
        let dev = self.members[i].dev;
        let headset = self.members[i].audio.is_some();
        self.bus.gate.forget(dev);
        let features = match look_up(&mut self.bus, dev, headset) {
            Ok(f) => f,
            Err(Fail::Io(e)) => return Err(e),
            Err(Fail::Error1(8 | 1)) => {
                self.members[i].gone(&mut self.bus.gate);
                return Ok(());
            }
            Err(_) => {
                self.relearn(i);
                self.members[i].sleep(now);
                return Ok(());
            }
        };
        if self.members[i].watches_power() && features.index(feature::HEADSET_BATTERY).is_none() {
            // The receiver answered the lookups for a headset that is off again
            // (whether it does is open question 8 there): keep what was known.
            self.relearn(i);
            self.members[i].switch_off(now);
            return Ok(());
        }
        let m = &mut self.members[i];
        if m.link != Link::Awake {
            tracing::info!("{}: awake again", m.name);
        }
        m.link = Link::Awake;
        m.battery_due = Some(now);
        let same = lighting::choose(&features) == m.variant;
        m.features = features;
        if (m.late || m.off_at_open)
            && let Some(index) = m.features.index(feature::NAME)
        {
            match read_name(&mut self.bus, dev, index) {
                Ok(Some(name)) => m.name = name,
                Ok(None) => {}
                Err(f) => return self.trouble(i, f),
            }
        }
        if let Some(a) = m.audio.as_mut() {
            a.found(&m.features);
            if let Err(f) = a.read(&mut self.bus) {
                return self.trouble(i, f);
            }
        }
        let m = &mut self.members[i];
        let Some(p) = m.painter.as_mut() else {
            return Ok(());
        };
        if !same {
            p.control = Control::Failed(
                "its lighting features changed; turn it off and on in Candela".into(),
            );
            return Ok(());
        }
        if !self.started || m.elsewhere {
            p.reindex(&m.features);
            return Ok(());
        }
        let held = p.control == Control::Held;
        let r = if held {
            p.woke(&mut self.bus, &m.features)
        } else if p.control == Control::Released && p.reindex(&m.features) {
            p.claim(&mut self.bus).map(|_| ())
        } else {
            Ok(())
        };
        match r {
            Ok(()) => Ok(()),
            Err(f) => self.trouble(i, f),
        }
    }

    /// Teaches the gate member `i`'s features again, as last looked up.
    fn relearn(&mut self, i: usize) {
        let m = &self.members[i];
        for &(number, index, version) in &m.features.0 {
            self.bus.gate.learn(m.dev, index, number);
            self.bus.gate.learn_version(m.dev, index, version);
        }
    }

    /// The periodic battery read. On a headset that tells when it is on, 0x1F20
    /// function 0 also says whether it still is.
    fn read_state(&mut self, i: usize) -> DeviceResult<()> {
        let m = &mut self.members[i];
        if m.watches_power()
            && let Some(index) = m.features.index(feature::HEADSET_BATTERY)
        {
            match read_power(&mut self.bus, index) {
                Ok(Some(b))
                    if m.features.battery().map(|f| f.0) == Some(feature::HEADSET_BATTERY) =>
                {
                    m.battery = Some(b);
                    return Ok(());
                }
                Ok(Some(_)) => {}
                Ok(None) => {
                    let now = self.bus.clock.now();
                    m.switch_off(now);
                    return Ok(());
                }
                Err(f) => return self.trouble(i, f),
            }
        }
        let m = &mut self.members[i];
        match read_battery(&mut self.bus, m.dev, &m.features) {
            Ok(b) => m.battery = b,
            Err(f) => self.trouble(i, f)?,
        }
        Ok(())
    }

    /// An off headset's 0x1F20, read now and then: a valid reading means it is on.
    fn check_power(&mut self, i: usize) -> DeviceResult<()> {
        let now = self.bus.clock.now();
        let Some(index) = self.members[i].features.index(feature::HEADSET_BATTERY) else {
            return Ok(());
        };
        match read_power(&mut self.bus, index) {
            Ok(Some(_)) => {
                tracing::info!("{}: the headset is on again", self.members[i].name);
                return self.wake(i);
            }
            Err(Fail::Io(e)) => return Err(e),
            Ok(None) | Err(_) => {}
        }
        let m = &mut self.members[i];
        if matches!(m.link, Link::Off { .. }) {
            m.link = Link::Off {
                next_check: now + OFF_CHECK,
            };
        }
        Ok(())
    }

    /// The headset member, if this is a headset.
    fn headset(&self) -> Option<usize> {
        self.members.iter().position(|m| m.audio.is_some())
    }

    /// Notifications and events collected so far (sections 3, 4.9 and 4.10).
    fn handle_events(&mut self) -> DeviceResult<()> {
        for msg in self.bus.take_events() {
            let now = self.bus.clock.now();
            if let Some(c) = protocol::connection(&msg) {
                tracing::debug!(
                    "{}: slot {} link {} (radio {:#04x}, kind {}, id {:04x})",
                    self.info.name,
                    c.slot,
                    if c.link_down { "down" } else { "up" },
                    c.protocol,
                    c.kind,
                    c.wireless_id
                );
                match self.member_at(c.slot) {
                    Some(i) if c.link_down => self.members[i].sleep(now),
                    Some(i) if self.members[i].link != Link::Gone => self.wake(i)?,
                    Some(_) => {}
                    None => tracing::info!(
                        "{}: a device ({:04x}) connected in slot {}; it gets lighting when the receiver is opened again",
                        self.info.name,
                        c.wireless_id,
                        c.slot
                    ),
                }
                continue;
            }
            if let Some(slot) = protocol::unpaired(&msg) {
                // Check the slot at the next tick: a ping tells gone from asleep.
                if let Some(i) = self.member_at(slot)
                    && self.members[i].link != Link::Gone
                {
                    self.members[i].link = Link::Asleep { next_ping: now };
                }
                continue;
            }
            if msg[0] != LONG {
                continue;
            }
            let dev = if msg[1] == 0 { CORDED } else { msg[1] };
            let Some(i) = self.member_at(dev) else {
                continue;
            };
            match self.members[i].features.number(msg[2]) {
                // Reconnected, or asks to be set up again.
                Some(feature::RECONNECTED) if msg[3] >> 4 == 0 && (msg[4] == 1 || msg[5] == 1) => {
                    self.wake(i)?
                }
                Some(feature::BATTERY_LEVEL) => {
                    if let Some(b) = protocol::battery_level(&msg) {
                        self.members[i].battery = Some(b);
                    }
                }
                Some(feature::BATTERY_UNIFIED) => self.members[i].battery_due = Some(now),
                // A headset behind its receiver: off when offsets 4 to 6 are 0, on
                // again with a valid reading (`logitech-headsets.md`, sections 4.4
                // and 7, golden packets 15 and 16).
                Some(feature::HEADSET_BATTERY)
                    if msg[3] >> 4 == 0 && self.members[i].watches_power() =>
                {
                    let m = &mut self.members[i];
                    if msg[4..7] == [0, 0, 0] {
                        m.switch_off(now);
                    } else if let Some(b) = protocol::headset_battery(&msg) {
                        if matches!(m.link, Link::Off { .. }) {
                            tracing::info!("{}: the headset is on again", m.name);
                            self.wake(i)?;
                        }
                        let m = &mut self.members[i];
                        if m.link == Link::Awake {
                            m.battery = Some(b);
                            m.battery_due = Some(now + BATTERY_EVERY);
                        }
                    }
                }
                // Sidetone changed on the headset (0x8300 version 1).
                Some(feature::SIDETONE) if msg[3] >> 4 == 0 => {
                    if let Some(a) = self.members[i].audio.as_mut() {
                        a.sidetone_changed();
                    }
                }
                // Lighting sync and activity events, keep-awake messages: nothing to do.
                _ => {}
            }
        }
        Ok(())
    }

    /// Timed duties: the events read so far, pings of sleeping devices, the 5 s
    /// control check, battery reads, and a device whose other connection let go
    /// of it.
    fn tick(&mut self) -> DeviceResult<()> {
        self.handle_events()?;
        for i in 0..self.members.len() {
            let now = self.bus.clock.now();
            match self.members[i].link {
                Link::Gone => continue,
                Link::Asleep { next_ping } => {
                    if now < next_ping {
                        continue;
                    }
                    match self.bus.ping(self.members[i].dev) {
                        Ok(_) => self.wake(i)?,
                        Err(Fail::Io(e)) => return Err(e),
                        Err(Fail::Error1(8 | 1)) => self.members[i].gone(&mut self.bus.gate),
                        Err(_) => self.members[i].sleep(now),
                    }
                    continue;
                }
                Link::Off { next_check } => {
                    if now >= next_check {
                        self.check_power(i)?;
                    }
                    continue;
                }
                Link::Awake => {}
            }
            if self.started && self.members[i].elsewhere {
                self.claim(i)?;
            }
            let m = &mut self.members[i];
            if self.started
                && let Some(p) = m.painter.as_mut()
                && let Err(f) = p.check(&mut self.bus)
            {
                self.lighting_trouble(i, f)?;
            }
            let m = &mut self.members[i];
            if m.link == Link::Awake && m.battery_due.is_some_and(|t| now >= t) {
                m.battery_due = Some(now + BATTERY_EVERY);
                self.read_state(i)?;
            }
            // A headset's settings: a level to read again, the user's changes to
            // send. Only while Candela drives it (`start` to `stop`).
            let m = &mut self.members[i];
            if m.link == Link::Awake
                && let Some(a) = m.audio.as_mut()
                && let Err(f) = a.tick(&mut self.bus, self.started)
            {
                self.trouble(i, f)?;
            }
        }
        Ok(())
    }

    /// Notes for the user: what is left alone and why, sleeping devices, modes.
    fn notes(&self) -> Vec<String> {
        let mut notes = self.open_notes.clone();
        for m in &self.members {
            let name = &m.name;
            if m.late {
                let slot = m.slot.map(|s| format!(" (slot {s})")).unwrap_or_default();
                notes.push(format!(
                    "{name}{slot} was asleep or off when Candela opened the receiver: it gets lighting \
                     once the receiver is opened again (turn it off and on in Candela)."
                ));
            } else if m.off_at_open {
                notes.push(format!(
                    "{name} was off when Candela opened it: its settings show once it is on. If it \
                     has lighting, turn it off and on in Candela once the headset is on."
                ));
            } else if matches!(m.link, Link::Off { .. }) {
                notes.push(format!(
                    "{name} is off or out of range: its settings and colours come back when it is \
                     on again."
                ));
            } else if m.link != Link::Awake {
                notes.push(format!(
                    "{name} is asleep, off or out of reach; its colours come back when it wakes."
                ));
            }
            if let Some(a) = m.audio.as_ref() {
                notes.extend(a.notes(name));
                if a.waiting() && !self.started {
                    notes.push(format!(
                        "{name}: a setting you changed goes out when Candela drives the headset again."
                    ));
                }
            }
            if m.variant == Variant::OldPerKey {
                notes.push(format!(
                    "{name}: per-key lighting through feature 0x8080 isn't supported yet."
                ));
            }
            if m.elsewhere {
                notes.push(format!(
                    "{name} is driven through its other connection (cable or receiver)."
                ));
            }
            match m.painter.as_ref().map(|p| &p.control) {
                Some(Control::Refused) => notes.push(format!(
                    "{name} refused software control of its lighting; Candela leaves it alone."
                )),
                Some(Control::GaveUp) => notes.push(format!(
                    "{name}: another program (Logitech G HUB, OpenRGB or Solaar?) took its lighting back \
                     twice within 30 seconds, so Candela let it go. Close that program, then turn the \
                     device off and on in Candela."
                )),
                Some(Control::Failed(why)) => notes.push(format!("{name}: lighting stopped: {why}.")),
                _ => {}
            }
            if m.onboard == Some(1) {
                notes.push(format!(
                    "{name} runs from its onboard profiles, which Candela doesn't change. If its colours \
                     don't show, that may be why."
                ));
            }
            if let Some((now, max)) = m.brightness {
                notes.push(format!(
                    "{name}: brightness {now} of {max}, set on the keyboard."
                ));
            }
        }
        notes
    }
}

impl<I: HidIo> Device for Logitech<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::live(self.fps).with_keepalive(TICK).with_note(
            "Colours go to the device's working memory only; nothing is saved on it, and its own \
             lighting comes back when Candela stops.",
        );
        for note in self.notes() {
            caps = caps.with_note(note);
        }
        if cfg!(windows) {
            caps = caps.with_note(DYNAMIC_LIGHTING);
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.started = true;
        for i in 0..self.members.len() {
            self.claim(i)?;
        }
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.tick()?;
        for i in 0..self.members.len() {
            let m = &mut self.members[i];
            if m.link != Link::Awake {
                continue;
            }
            let (Some(p), Some(leds)) = (m.painter.as_mut(), colors.get(m.leds.clone())) else {
                continue;
            };
            if let Err(f) = p.paint(&mut self.bus, leds, self.fps) {
                self.lighting_trouble(i, f)?;
            }
        }
        Ok(())
    }

    /// Also reads what came in while nothing was asked: frames read their replies,
    /// and the events among them, on their own.
    fn keepalive(&mut self) -> DeviceResult<()> {
        self.tick()?;
        self.bus.poll().map_err(DeviceError::from)?;
        self.handle_events()
    }

    /// Also reads a headset's settings and equaliser again (`logitech-headsets.md`,
    /// section 10: "when the user opens the settings"), and asks an off headset
    /// whether it is on.
    fn refresh(&mut self) -> DeviceResult<()> {
        for i in 0..self.members.len() {
            match self.members[i].link {
                Link::Awake => {}
                Link::Off { .. } => {
                    self.check_power(i)?;
                    continue;
                }
                _ => continue,
            }
            self.read_state(i)?;
            let m = &mut self.members[i];
            if m.link == Link::Awake
                && let Some(a) = m.audio.as_mut()
                && let Err(f) = a.read(&mut self.bus)
            {
                self.trouble(i, f)?;
            }
        }
        Ok(())
    }

    fn options(&self) -> Vec<DeviceOption> {
        if !self.settings {
            return Vec::new();
        }
        self.members
            .iter()
            .filter_map(|m| Some(m.audio.as_ref()?.options(m.link == Link::Awake)))
            .flatten()
            .collect()
    }

    /// A headset setting the user changed: kept, and sent once it has stood for
    /// half a second (see [`audio`]). While the headset is off or Candela is paused
    /// it waits, and the user is told so.
    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if !self.settings {
            return Err(DeviceError::Unsupported(RULE_NO_SETTINGS.into()));
        }
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        let Some(i) = self.headset() else {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        };
        let now = self.bus.clock.now();
        let m = &mut self.members[i];
        if let Some(a) = m.audio.as_mut() {
            a.want(key, &value, now)?;
        }
        if m.link != Link::Awake {
            Err(DeviceError::Unsupported(AWAY.into()))
        } else if !self.started {
            Err(DeviceError::Unsupported(PAUSED.into()))
        } else {
            Ok(())
        }
    }

    /// The emptiest battery of the devices that answer now; none while they sleep, are
    /// off or gone, so an old level isn't shown or warned about as today's.
    fn battery(&self) -> Option<Battery> {
        self.members
            .iter()
            .filter(|m| m.link == Link::Awake)
            .filter_map(|m| m.battery)
            .min_by_key(|b| b.percent)
    }

    fn sleep_lighting(&self) -> SleepLighting {
        if self.members.iter().any(|m| m.painter.is_some()) {
            SleepLighting::off_and_dim().with_effect("own", "Its own lighting")
        } else {
            SleepLighting::off_and_dim()
        }
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            // The stop sequence: the devices show their own lighting again.
            SleepShow::Effect("own") => self.stop(),
            _ => sleep::show_as_frames(self, show),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.started = false;
        let mut result = Ok(());
        for m in &mut self.members {
            let Some(p) = m.painter.as_mut() else {
                continue;
            };
            if m.link == Link::Awake {
                match p.release(&mut self.bus) {
                    Ok(()) => {}
                    // Unplugged: nothing to give back.
                    Err(Fail::Io(DeviceError::Disconnected)) => {}
                    Err(Fail::Io(e)) if result.is_ok() => result = Err(e),
                    Err(e) => tracing::debug!("{}: giving the lighting back: {e}", m.name),
                }
            } else {
                // Asleep: its claim went with the link.
                self.bus.gate.released(m.dev);
                p.control = Control::Released;
            }
            p.reset();
            m.elsewhere = false;
        }
        free_units(self.owner);
        result
    }
}

impl<I: HidIo> Drop for Logitech<I> {
    fn drop(&mut self) {
        if self.started {
            let _ = self.stop();
        }
        free_units(self.owner);
    }
}

/// The interface's long collection, and its short one where that is a separate
/// device path (Windows lists each collection on its own; on Linux one node
/// carries every report id).
fn collections<'a>(
    api: &'a HidApi,
    info: &'a hidapi::DeviceInfo,
) -> (&'a hidapi::DeviceInfo, Option<&'a hidapi::DeviceInfo>) {
    let key = hid_util::physical_key(info);
    let siblings: Vec<&hidapi::DeviceInfo> = api
        .device_list()
        .filter(|d| {
            d.vendor_id() == info.vendor_id()
                && d.product_id() == info.product_id()
                && d.interface_number() == info.interface_number()
                && d.usage_page() == info.usage_page()
                && hid_util::physical_key(d) == key
        })
        .collect();
    // The usage's low byte names the report size: 0x01 short, 0x02 long (section 2).
    let by_size = |size: u16| {
        siblings
            .iter()
            .copied()
            .find(|d| d.usage() & 0x00FF == size)
    };
    let long = by_size(0x02).unwrap_or(info);
    let short = by_size(0x01).filter(|s| s.path() != long.path());
    (long, short)
}

/// Whether a device with ids `vid`:`pid` is the one `entry` names: else a device
/// rule opened it as that device, and a headset gets none of its settings.
fn own_ids(vid: u16, pid: u16, entry: &SupportedDevice) -> bool {
    (vid, pid) == (entry.vid, entry.pid.unwrap_or(pid))
}

/// What [`open`] makes of a device with the real ids `vid`:`pid` that `entry`
/// matched, by its own checks before anything is opened: `None`, refused; else
/// whether settings are offered and written (`crate::rules`' table of drivers
/// with settings).
#[cfg(test)]
pub(crate) fn settings_for(vid: u16, pid: u16, entry: &SupportedDevice) -> Option<bool> {
    if pid == bolt::UPDATE_PID || entry.pid == Some(bolt::PID) && pid != bolt::PID {
        return None;
    }
    Some(is_headset(entry) && own_ids(vid, pid, entry))
}

/// Opens one matched interface: a corded device, or a receiver with its devices.
/// A headset's interface is checked first: HID++ only, nothing of Centurion
/// (`logitech-headsets.md`, section 2), from what it declares; nothing is sent
/// before.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    // The Bolt receiver waiting for firmware, whatever a device rule calls it.
    if info.product_id() == bolt::UPDATE_PID {
        return (Err("the receiver is in update mode".into()), Vec::new());
    }
    let is_bolt = entry.pid == Some(bolt::PID);
    if is_bolt && info.product_id() != bolt::PID {
        let why = "only Logitech's own Bolt receiver is opened as one";
        return (Err(why.into()), Vec::new());
    }
    let (long, short) = collections(api, info);
    let handle = match hid_util::open_device(api, long) {
        Ok(h) => h,
        Err(e) => return (Err(e), Vec::new()),
    };
    // Headsets use long reports only (section 3 there).
    let short = if is_headset(entry) {
        if let Err(e) = logitech_interface::examine(api, long, &handle)
            .and_then(|i| logitech_interface::hidpp_headset(&i))
        {
            return (Err(e), Vec::new());
        }
        None
    } else {
        short
    };
    let short = match short.map(|s| hid_util::open_device(api, s)).transpose() {
        Ok(s) => s,
        Err(e) => return (Err(e), Vec::new()),
    };
    if is_bolt {
        return (bolt::open(long, handle, short, entry.name), Vec::new());
    }
    // The entry's id decides what it is: a device rule opens a new id as the
    // device it names.
    let pid = entry.pid.unwrap_or(info.product_id());
    let headset = is_headset(entry);
    let meta = Meta {
        id: hid_util::device_id(DRIVER, info),
        location: long.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        pid,
        name: entry.name,
        headset,
        settings: own_ids(info.vendor_id(), info.product_id(), entry),
    };
    let slots = RECEIVERS.iter().find(|r| r.0 == pid).map(|r| r.1);
    let gate = match slots {
        Some(s) => Gate::receiver(s),
        None if headset => Gate::headset(),
        None => Gate::corded(),
    };
    let mut bus = Bus::new(handle, short, gate, Clock::default());
    bus.drain();
    let opened = match slots {
        Some(s) => Logitech::receiver(bus, meta, s),
        None => Logitech::corded(bus, meta),
    };
    match opened {
        Ok(d) => {
            let notes = d.open_notes.clone();
            (Ok(Box::new(d)), notes)
        }
        Err(e) => (Err(e), Vec::new()),
    }
}

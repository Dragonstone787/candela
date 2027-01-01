//! Lian Li wireless devices on the L-Wireless SYNC controller: UNI FAN SL-INF,
//! SL V3, TL and CL Wireless fans, the FLEX fans (SL-INF, TL, SL, CL) and the P28
//! V2, the HydroShift II LCD-C and LCD-S Wireless coolers, the Strimer Plus
//! Wireless, the LANCOOL 217 INF and Vector V150 INF cases' fans, the Universal
//! Screen 8.8″ Wireless's LED ring, and any other fan type a component describes.
//!
//! The FLEX fans, the P28 V2 and the cases' names are built from Candela's own
//! description, `docs/protocols/lianli-flex.md`; everything else is a port.
//!
//! **Experimental**, untested on real hardware. The protocol, timing and safety
//! rules are ported from lian-li-linux (<https://github.com/sgtaziz/lian-li-linux>,
//! commit 09b7ffecc8, whose README marks the wireless SL-INF, SL V3, TL,
//! HydroShift II and Strimer as tested on hardware, the CL and RL120, the two
//! cases and the Universal Screen as not yet):
//! `crates/lianli-devices/src/wireless/` (`mod.rs`, `discovery.rs`,
//! `controller.rs`, `transport.rs`, `fan_speed.rs`, `fan_type.rs`, `rgb.rs`,
//! `aio.rs`, `adapters/mod.rs`),
//! `crates/lianli-daemon/src/controllers/rgb/live_wireless.rs` and
//! `crates/lianli-daemon/src/controllers/aio.rs`, and the LED layouts in
//! `crates/lianli-media/src/rgb/` (see `layouts.rs`), cross-checked with
//! FanControl.LianLi's `docs/wireless.md` (MIT).
//! lian-li-linux's licence:
//!
//! ```text
//! MIT License
//!
//! Copyright (c) 2026 sgtaziz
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
//!
//! The tinyuz compression is ported from tinyuz (MIT), see `tinyuz.rs`.
//!
//! # The hardware
//!
//! The controller is two USB devices, a transmitter (`0416:8040` or `1a86:e304`)
//! that carries every command out and a receiver (`0416:8041` or `1a86:e305`) that
//! reports every device it hears. Neither is HID: on Windows they need the WinUSB
//! driver L-Connect 3 installs, and only one program can hold them, so L-Connect
//! must not run. Each wireless device is one RF device with a 6-byte address,
//! bound to the controller (its master) in L-Connect: a cluster of one to four
//! fans with its receiver module on its left or right end, a cooler, a Strimer, a
//! case's fans, a screen's ring. The receiver reports what each one is: its
//! device type, and each fan's type code.
//!
//! # What Candela does
//!
//! Read only as far as pairing goes: it finds the devices already bound to this
//! controller and never binds new ones, unbinds, re-pairs, or changes the
//! controller's channel. The one exception: a device bound here that latched a
//! wrong channel or receiver slot from a radio frame meant for something else
//! (seen on the owner's SL-INF Wireless: channel 20, slot 20, the clock frame's
//! filler) is sent back to the controller's channel with lian-li-linux's bind
//! frame until it is there, unless its "Put it back" option is off. Nothing of
//! it is saved on the device. Its page and the "Needs attention" list say so
//! while it is out of place ([`Device::warning`]; see `radio.rs`). Each bound
//! device it knows becomes a device
//! (`kinds.rs` tells them apart):
//! - A fan cluster, when a component ([`candela_core::products::component`])
//!   describes its fans: the one the registry has for `lianli_wireless:<code>`,
//!   the type code of the cluster's first fan (L-Connect, too, goes by the first
//!   fan), as long as all its fans' LEDs fit in one upload (255). Its fans are
//!   zones left to right; SL-INF fans, FLEX or not, and fans only a component
//!   lights, run right to left on the wire when the receiver is on the right, and
//!   are drawn mirrored then (the SL-INF FLEX: when it is on the left). An SL FLEX
//!   fan takes 26 colours, sent as [`protocol::sl_flex_bytes`] lays them out.
//!   Candela's own components are the UNI FAN SL-INF Wireless (codes 36-39, 44 LEDs
//!   per fan, [`candela_core::products::lianli::sl_inf_wireless`]) and those of
//!   [`component::lianli_wireless_layouts`] (SL V3, TL and CL Wireless, the FLEX
//!   fans and the P28 V2); the user's replaces the layout for its codes, or lights
//!   a fan type Candela doesn't know (Modules → Lian Li L-Wireless → Custom
//!   hardware).
//! - A HydroShift II LCD-C or LCD-S Wireless (device types 10 and 11): the pump
//!   head's ring, then its fans; its fans' speed, its pump, its coolant
//!   temperature. Its screen needs its USB cable (Candela's screens).
//! - A Strimer Plus Wireless (device types 1-4; lian-li-linux knows no LEDs for
//!   5-9, which are left alone), a LANCOOL 217 INF or Vector V150 INF case's fans
//!   (device types 65 and 66), the Universal Screen 8.8″ Wireless's LED ring
//!   (device type 88): lighting, and the V150's fans' speed. Their LEDs, and the
//!   cooler's, are lian-li-linux's (`layouts.rs`).
//!
//! Every device gets:
//! - **Lighting**: lighting that repeats (a wave, breathing, a colour cycle) goes
//!   up once as a looped animation that the device plays smoothly on its own, in
//!   step with the controller's clock: the engine's exact cycle of the effect
//!   ([`Device::offer_cycle`]), or a period found in the live frames. Lighting
//!   that flows on without repeating (fire, plasma, twinkling) goes up as the
//!   engine's seamless loop of it, smooth first, long second: 10 s of quick
//!   lighting at 20 frames a second, 20 s of slow at about 5. As long a part of it
//!   as fits the device's memory (12 KiB compressed) at that pace goes up, at least
//!   3 s (whole laps of a wave under it), thinned out only when even that doesn't
//!   fit: fire for one fan 7.5 s at 20 a second, for three and four 3 s at 18 and
//!   13. Anything
//!   else is live: every frame a radio upload, a one-frame animation the device
//!   then shows on its own, at most 5 per second per device and about 6.6 in all
//!   (lian-li-linux's live limits), evenly paced (`pacing.rs`). Which of the two
//!   it does, and why, is [`Device::playback`]. An upload the device doesn't
//!   report running (part of it was lost on the air) goes out again within a
//!   fraction of a second, as L-Connect does, and lighting that stands still
//!   goes out again within a second and then every 5 s even when the device
//!   reports it (it may report an upload whose data was lost; see `radio.rs`).
//!   Uploads live in the device's memory only: the flash commit L-Connect sends
//!   after a look (RF `0x15`) is never sent, nor is anything else that may
//!   write flash. When Candela stops, the device keeps the last frame until
//!   L-Connect gives it its saved look again or it loses power.
//! - **Clock**: while any device's lighting runs or a speed is held, the clock
//!   broadcast goes out every second, as L-Connect sends it; without it the fans
//!   fall back to their own behaviour and their speed can jump (lian-li-linux).
//!
//! And where it has them:
//! - **Fan speed**, SL-INF, SL V3, TL and CL Wireless, FLEX and P28 V2 clusters
//!   (by their type code, whichever component lights them), a HydroShift II's fans
//!   and a V150's: one fan channel. Nothing until the service sets the channel; then the
//!   duty on every fan, never below the fans' floor (lian-li-linux's
//!   `min_duty_percent`: 11 % for SL-INF and TL fans, which is L-Connect's for
//!   SL-INF, 10 % for TL LCD and CL fans, the cooler's and the V150's, 14 % for
//!   SL V3 fans; the description's 11 % for TL FLEX, 14 % for SL FLEX and 10 %
//!   for SL-INF FLEX and CL FLEX fans, and 10 % for the P28 V2, whose own is 8;
//!   never 0, nor the 1 % L-Connect sends FLEX fans for "stop"), once it is more than
//!   2 % from the last one sent, and again while the fans report another (each speed
//!   frame can be seen in the lighting: see `radio.rs`). CL and CL FLEX fans' PWM goes through lian-li-linux's filter
//!   (153 and 154 go out as 152, 155 as 156); a cooler's speed frame keeps its
//!   pump's slot at lian-li-linux's 128. A duty the service stops setting (its
//!   fan control is gone) doesn't stay forever: after 10 s the fans get full
//!   speed until the service sets one again (`radio::STALE_AFTER`). Handing it
//!   back (`Hardware`) or releasing it stops the sending: Candela sends no
//!   "follow the motherboard" command (SL V3 fans have one, which Candela leaves
//!   out), so the fans then run as they do without software. A release fails until
//!   the last duty has gone out: fans that aren't heard would keep an older one,
//!   and the service would take them for left as the user wants. The speed shown is
//!   the slowest fitted fan's, so that one that stands still shows.
//!   Other fan types get no fan channel and never a speed command: their lowest
//!   safe duty is not known.
//! - **Pump**, a HydroShift II's: one pump channel, a share of the pump's top
//!   speed (2500 rpm on the LCD-C, 3200 on the LCD-S), never below 1600 rpm (64 %
//!   and 50 %), the slowest lian-li-linux runs them. It goes out as lian-li-linux
//!   sends it, as the pump timer in the cooler's parameter frame (RF `0x21`), at
//!   once when it changes and every second, with the same stale rule as fans.
//!   That frame also carries the cooler's screen settings, which Candela doesn't
//!   drive: it sends lian-li-linux's defaults (the first theme, brightness 80,
//!   white text, no rotation, no CPU or GPU figures), so they replace L-Connect's
//!   while Candela drives the pump. The screen-mode command L-Connect sends with
//!   it (`0x19`) is never sent.
//! - **Coolant temperature**, a HydroShift II's: a sensor, from its record.
//!
//! All devices of a controller share it: one thread does the radio work (see
//! `radio.rs`) while the devices hand it frames and speeds. What it drives, the
//! driver of the FLEX fans' own USB cable leaves alone (`reach.rs`).

mod kinds;
mod layouts;
mod live_loop;
mod pacing;
mod protocol;
mod radio;
mod reach;
mod tinyuz;
mod usb;

/// The transmitter's and the receiver's USB ids (vendor, product).
pub use protocol::{RX_IDS, TX_IDS};
// Shared with the driver of the same fans on their own USB cable.
pub(crate) use radio::MB_LIGHT;

/// Both dongles of the controller.
pub const IDS: [(u16, u16); 4] = [TX_IDS[0], TX_IDS[1], RX_IDS[0], RX_IDS[1]];
// Shared with the driver of the same fans on their own USB cable.
pub(crate) use kinds::{Family, cl_filter};
pub(crate) use protocol::{Mac, SL_FLEX_BRIGHTEST, SL_FLEX_COUNT, mac_text};
pub(crate) use reach::{REACH, Reach};
pub(crate) use usb::{IN_USE, location, place};

/// Why a cooler that also hangs on a USB cable of its own must get nothing by cable
/// (third check): Candela's radio drives the device with the radio address `address`,
/// as the cable's readings give it, or reached it within the last ten seconds. `None`:
/// the cable may drive it. For the HydroShift II's cable driver (`candela-lcd`).
pub fn driven_by_radio(address: &[u8; 6]) -> Option<&'static str> {
    REACH.why_silent(address, &[0; 6], Instant::now())
}

use crate::SupportedDevice;
use candela_core::Resend;
use candela_core::products::catalog::SL_INF_WIRELESS_120;
use candela_core::products::component::{
    self, ComponentDef, ComponentSet, ComponentSource, Fit, SL_INF_WIRELESS_ID,
};
use candela_core::products::lianli::sl_inf_wireless;
use candela_core::products::{Drawing, Model, ModelBuilder};
use candela_core::{
    Attached, AttachedChannel, AttachedDevice, AttachedFan, Capabilities, Detection, Device,
    DeviceError, DeviceInfo, DeviceOption, DeviceKind, DeviceResult, FanChannel, FanFound, FanReading, FanSet,
    LightCycle, Playback, Rgb, SensorKind, SensorReading, ZoneInfo,
};
use kinds::{Kind, PUMP_LOWEST_RPM};
use protocol::{MAX_UPLOAD_LEDS, Record, SL_INF_LEDS};
use radio::{Control, Dongles, Radio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "lianli_wireless";

/// The name the controller goes by in notes.
const NAME: &str = "Lian Li L-Wireless SYNC controller";

const fn entry(vid: u16, pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "Lian Li",
        name,
        vid,
        pid: Some(pid),
        interface: None,
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// The controller's transmitters (first and second version, under one name so the
/// hardware list shows one row), for the hardware list. They are raw USB, not HID:
/// [`detect`] finds them, never the HID scan.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x0416, 0x8040, SUPPORTED_NAME),
    entry(0x1A86, 0xE304, SUPPORTED_NAME),
];
const SUPPORTED_NAME: &str = "L-Wireless SYNC controller (UNI FAN SL-INF, SL V3, TL and CL Wireless, \
     HydroShift II Wireless, Strimer Plus Wireless, Lancool 217 and V150 Wireless, Universal Screen 8.8″ \
     Wireless's lighting; other fans with a component)";

/// The fan channel of every device whose fans' speed Candela sets.
pub const FAN_CHANNEL: &str = "fans";
/// A HydroShift II's pump channel.
pub const PUMP_CHANNEL: &str = "pump";
/// Live uploads per second the controller manages in all (one every 150 ms), and
/// per device (one every 200 ms); the radio thread keeps to these.
const TOTAL_FPS: f32 = 6.6;
const CLUSTER_FPS: f32 = 5.0;
/// Frames a second a device takes from the engine: what the radio thread records
/// to find repeating lighting, which then plays as a loop at up to this rate (one
/// frame per 50 ms slot, `live_loop::SLOT`); other frames go out as live uploads
/// at the rates above.
const FEED_FPS: f32 = 20.0;

/// The option that sends a cluster back when it reports itself out of place.
const OPT_PUT_BACK: &str = "put_back";
const PUT_BACK_HELP: &str = "On by default. Sometimes a wireless cluster takes bytes of a radio message meant \
    for others as its own channel and receiver slot, and then nothing reaches it (its lighting freezes or \
    lags, its speed isn't followed). When it reports such a place for 1.5 s, Candela sends it back to the \
    controller's channel at a free slot with the same bind message L-Connect and lian-li-linux use, and \
    tries again after 2, 4, 8 and 16 s, then once a minute. Nothing is saved on the fans: after a power \
    cut they return to where they were stored. Turn it off to leave such a cluster alone; then L-Connect, \
    opened once, puts it back.";

/// What [`detect`] found.
#[derive(Default)]
pub struct Detected {
    /// One device per bound device Candela can light.
    pub devices: Vec<Box<dyn Device>>,
    /// Problems and things left alone, for the user.
    pub notes: Vec<String>,
}

/// Names of the wireless controllers on USB, for the "found but not opened" list
/// (nothing is opened).
pub fn present() -> Vec<String> {
    if usb::on_usb() == Some(true) {
        vec![NAME.to_string()]
    } else {
        Vec::new()
    }
}

/// Candela doesn't use the controller (its module is off, or it is handed back), so
/// another program may: fans bound to it get nothing over their own USB cable. Only
/// needed where no device of it was let go of, which says the same.
pub fn leave() {
    REACH.elsewhere(true);
}

/// Finds the controller, opens both dongles and makes a device for every device
/// bound to it that Candela can light (fan clusters by the registry's components
/// as it is now: the service looks for devices again after the components
/// change). Without such devices nothing stays open.
pub fn detect() -> Detected {
    let mut out = Detected::default();
    let found = match usb::find() {
        Ok(f) => f,
        Err(e) => {
            tracing::debug!("{NAME}: {e}");
            return out;
        }
    };
    let (tx, rx) = match (found.tx, found.rx) {
        (None, None) => {
            // One plugged in later isn't Candela's before it is opened.
            leave();
            return out;
        }
        (Some(tx), Some(rx)) => (tx, rx),
        (tx, _) => {
            // Half of one drives nothing.
            REACH.elsewhere(false);
            let (has, lacks) = if tx.is_some() {
                ("transmitter", "receiver")
            } else {
                ("receiver", "transmitter")
            };
            out.notes.push(format!(
                "{NAME}: only its {has} is on USB; the {lacks} is needed too (replug the controller)"
            ));
            return out;
        }
    };
    if found.extra > 0 {
        out.notes.push(format!(
            "{NAME}: {} more wireless dongle(s) left alone; Candela drives one controller",
            found.extra
        ));
    }
    let location = usb::location(&tx);
    let io = match usb::UsbDongles::open(&tx, &rx) {
        Ok(io) => io,
        Err(e) => {
            // Whoever has it may drive what is bound to it.
            REACH.elsewhere(e.contains(IN_USE));
            out.notes.push(format!("{NAME}: {e}"));
            return out;
        }
    };
    let (devices, notes) = open_clusters(Box::new(io), &location, &REACH);
    out.devices = devices;
    out.notes.extend(notes);
    out
}

/// Connects to the controller over `io` and makes the devices (separate from
/// [`detect`] for the tests).
fn open_clusters(
    io: Box<dyn Dongles>,
    location: &str,
    reach: &'static Reach,
) -> (Vec<Box<dyn Device>>, Vec<String>) {
    let opened = open_clusters_with(io, location, &component::registry(), reach);
    if opened.0.is_empty() {
        // Nobody else has it, as Candela could open it, and Candela drives nothing by it.
        reach.elsewhere(false);
    }
    opened
}

/// [`open_clusters`] with the components of `set`.
fn open_clusters_with(
    io: Box<dyn Dongles>,
    location: &str,
    set: &ComponentSet,
    reach: &'static Reach,
) -> (Vec<Box<dyn Device>>, Vec<String>) {
    let mut notes = Vec::new();
    let mut radio = Radio::new(io, format!("L-Wireless SYNC ({location})"));
    radio.reach = reach;
    if let Err(e) = radio.connect() {
        notes.push(format!("{NAME}: {e}"));
        return (Vec::new(), notes);
    }
    let Some(master) = radio.master() else {
        return (Vec::new(), notes);
    };
    let channel = radio.channel();
    let bound: Vec<Record> = radio
        .table()
        .iter()
        .map(|h| h.rec.clone())
        .filter(|r| r.bound_to(&master))
        .collect();
    let mut usable: Vec<(Record, Plan)> = Vec::new();
    // Devices of a kind Candela doesn't know, and of the kinds it knows.
    let (mut others, mut known) = (0, 0);
    for r in bound {
        let kind = Kind::of(&r);
        let plan = match kind {
            Kind::Fans(_) if r.is_fan_group() => FanLayout::of(&r, set).map(|l| Plan::fans(&r, l)),
            Kind::Fans(_) | Kind::Unknown(_) => {
                others += 1;
                continue;
            }
            _ => Plan::built_in(&r, kind),
        };
        known += 1;
        let what = plan.as_ref().map_or_else(|_| kind.name().to_string(), |p| p.label.clone());
        let mac = mac_text(&r.mac);
        if let (Kind::Fans(_), Some(types)) = (kind, r.mixed_types()) {
            let types: Vec<String> = types.iter().map(u8::to_string).collect();
            notes.push(format!(
                "{NAME}: {what} {mac} has fans of different types ({}); the first fan's type, {}, \
                 decides how all of them are lit, as in L-Connect",
                types.join(", "),
                r.fan_type()
            ));
        }
        // Out of place (another channel, a slot L-Connect never hands out): still
        // a device, so its page and the Devices list say so, and the radio sends
        // it back unless its "Put it back" option is off (see `radio.rs`).
        if !(r.valid_address() && r.channel == channel) {
            notes.push(format!(
                "{NAME}: {what} {mac} is bound to it but reports channel {} and receiver slot {} \
                 (the controller is on channel {channel}); Candela sends it back to channel {channel} \
                 unless its \"Put it back\" option is off (its page says how that goes)",
                r.channel, r.rx
            ));
        }
        match plan {
            Ok(plan) => usable.push((r, plan)),
            Err(note) => notes.push(note),
        }
    }
    if others > 0 {
        notes.push(format!(
            "{NAME}: {others} other wireless device(s) bound to it are not supported yet and are left alone \
             (while Candela holds the controller, L-Connect can't drive them either)"
        ));
    }
    if usable.is_empty() {
        if known == 0 {
            notes.push(format!(
                "{NAME}: no wireless fans or other devices Candela knows are heard bound to it (bind them \
                 in L-Connect first)"
            ));
        }
        return (Vec::new(), notes);
    }
    // What one device gets as live uploads, for its notes; it takes frames faster.
    let fps = (TOTAL_FPS / usable.len() as f32).min(CLUSTER_FPS);
    let indices: Vec<usize> = usable
        .iter()
        .map(|(r, plan)| radio.add_cluster(r, plan.label.clone(), plan.control))
        .collect();
    let ctl = match Controller::start(radio) {
        Ok(ctl) => ctl,
        Err(e) => {
            notes.push(format!("{NAME}: cannot start its thread: {e}"));
            return (Vec::new(), notes);
        }
    };
    let devices = usable
        .into_iter()
        .zip(indices)
        .map(|((rec, plan), idx)| {
            Box::new(WirelessDevice::new(
                Arc::clone(&ctl),
                idx,
                &rec,
                location,
                channel,
                fps,
                plan,
            )) as Box<dyn Device>
        })
        .collect();
    (devices, notes)
}

/// How a fan cluster's fans are lit and drawn: from the component the registry
/// has for their type, else Candela's own.
#[derive(Clone, Debug)]
struct FanLayout {
    def: Arc<ComponentDef>,
    /// The first fan's type code, and what it says the fans are.
    code: u8,
    family: Family,
    /// Candela's own SL-INF Wireless component: named, drawn and lit exactly as
    /// before there were components ([`sl_inf_wireless`]), as the demo cluster is.
    builtin: bool,
    /// Candela's own layout for fans the driver knows (SL V3, TL and CL
    /// Wireless, the FLEX fans, the P28 V2): named as their type is, LCD models apart.
    named_by_type: bool,
}

impl FanLayout {
    /// The layout of the fan group `rec`: the component for its first fan's type,
    /// if there is one and the whole cluster fits in one upload. Otherwise the note
    /// that says why it is left alone.
    fn of(rec: &Record, set: &ComponentSet) -> Result<Self, String> {
        let code = rec.fan_type();
        let family = Family::of(code);
        let mac = mac_text(&rec.mac);
        // A file with the id of Candela's own layout takes its place in the list;
        // for a type it no longer fits, Candela's is still used.
        let Some(def) = set
            .for_fit(Fit::LianLiWireless(code))
            .or_else(|| layouts::fan_component(code))
        else {
            return Err(format!(
                "{NAME}: the fans {mac} (fan type {code}) bound to it are left alone: no component \
                 describes that type's LEDs yet; make or import one for {} (Modules → Lian Li L-Wireless \
                 → Custom hardware). While Candela holds the controller, L-Connect can't drive them either",
                Fit::LianLiWireless(code).text()
            ));
        };
        let own = !set
            .iter()
            .any(|r| r.source == ComponentSource::User && Arc::ptr_eq(&r.def, &def));
        let builtin = own && def.id == SL_INF_WIRELESS_ID;
        let layout = Self {
            def,
            code,
            family,
            builtin,
            named_by_type: own && family.leds_per_fan().is_some(),
        };
        let per_fan = if family == Family::SlFlex {
            layout.leds().max(protocol::SL_FLEX_COUNT)
        } else {
            layout.leds()
        };
        let total = usize::from(rec.fans) * per_fan;
        if total > MAX_UPLOAD_LEDS {
            return Err(format!(
                "{NAME}: {} {mac} is left alone: {} fans of {} LEDs (the component {}) make {total}, \
                 and one lighting upload carries at most {MAX_UPLOAD_LEDS}",
                layout.label(),
                rec.fans,
                layout.leds(),
                layout.def.id
            ));
        }
        Ok(layout)
    }

    /// LEDs per fan.
    fn leds(&self) -> usize {
        if self.builtin {
            SL_INF_LEDS
        } else {
            self.def.led_count()
        }
    }

    /// What the fans are, for names and logs.
    fn label(&self) -> &str {
        if self.builtin {
            "SL-INF Wireless"
        } else if self.named_by_type {
            self.family.name()
        } else {
            &self.def.name
        }
    }

    fn vendor(&self) -> String {
        match self.def.vendor.trim() {
            v if !v.is_empty() && !self.builtin => v.to_string(),
            _ => "Lian Li".to_string(),
        }
    }

    /// The drawing and zones of a cluster of `fans` fans.
    fn model(&self, fans: u8, right: bool) -> Model {
        if self.builtin {
            cluster_model(fans, right)
        } else {
            let sided = self.family.reversed_on_the_right();
            component_model(&self.def, fans, self.family.mirrored(right), sided.then_some(right))
        }
    }
}

/// How a device bound to the controller is lit, drawn and driven.
#[derive(Clone, Debug)]
struct Plan {
    kind: Kind,
    /// What it is, in names and logs (`"SL-INF Wireless"`).
    label: String,
    vendor: String,
    /// Its product id: its component's, or its built-in drawing's.
    product: String,
    device_kind: DeviceKind,
    model: Model,
    /// LEDs per fan on the wire, when its fans run right to left there
    /// (`reversed`); otherwise its LEDs go out in order.
    per_fan: usize,
    reversed: bool,
    /// Its fans, in its name (`"· 3 fans"`) and its fan channel.
    fans: u8,
    named_fans: bool,
    /// What Candela may set on it.
    control: Control,
    /// What its capabilities say about its LED layout.
    notes: Vec<String>,
}

impl Plan {
    /// A fan cluster lit by `layout`.
    fn fans(rec: &Record, layout: FanLayout) -> Self {
        let fans = rec.fans.clamp(1, 4);
        let mut notes = Vec::new();
        if !layout.builtin {
            notes.push(format!(
                "LED layout: the component {} ({}), for fan type {}.",
                layout.def.name, layout.def.id, layout.code
            ));
        }
        Self {
            kind: Kind::Fans(layout.family),
            label: layout.label().to_string(),
            vendor: layout.vendor(),
            // The component's id: SL_INF_WIRELESS_120 for Candela's own, as before.
            product: layout.def.id.clone(),
            device_kind: DeviceKind::Fan,
            model: layout.model(fans, rec.right),
            per_fan: layout.leds(),
            reversed: rec.right && layout.family.reversed_on_the_right(),
            fans,
            named_fans: true,
            control: Control {
                fans: layout.family.min_duty(),
                pump: None,
            },
            notes,
        }
    }

    /// A cooler, a Strimer, a case's fans or a screen's ring, with its built-in
    /// layout ([`layouts`]); otherwise the note that says why it is left alone.
    fn built_in(rec: &Record, kind: Kind) -> Result<Self, String> {
        let mac = mac_text(&rec.mac);
        let (look, device_kind) = match kind {
            Kind::WaterBlock(wb) => (layouts::water_block(wb, rec.fans), DeviceKind::Cooler),
            Kind::Strimer(dt @ 5..) => {
                return Err(format!(
                    "{NAME}: the {} {mac} (device type {dt}) is left alone: lian-li-linux knows the LEDs of \
                     device types 1 to 4 only. While Candela holds the controller, L-Connect can't drive \
                     it either",
                    kind.name()
                ));
            }
            Kind::Strimer(dt) => (layouts::strimer(dt), DeviceKind::LedStrip),
            Kind::Lancool217 => (layouts::case(false), DeviceKind::Fan),
            Kind::LancoolV150 => (layouts::case(true), DeviceKind::Fan),
            Kind::ScreenRing => (layouts::screen_ring(), DeviceKind::Other),
            Kind::Fans(_) | Kind::Unknown(_) => (None, DeviceKind::Other),
        };
        let Some(look) = look else {
            return Err(format!(
                "{NAME}: the {} {mac} ({} fans) is left alone: Candela has no LED layout for it",
                kind.name(),
                rec.fans
            ));
        };
        let total: usize = look.model.zones.iter().map(|z| z.led_count).sum();
        // The frames are as long as lian-li-linux's.
        if kind.leds(rec.fans) != Some(total) {
            return Err(format!(
                "{NAME}: the {} {mac} is left alone: its drawing has {total} LEDs, not lian-li-linux's {:?}",
                kind.name(),
                kind.leds(rec.fans)
            ));
        }
        // The cooler's and the V150's fans have their speed set; lian-li-linux
        // sets none on the others.
        let fans = match kind {
            Kind::WaterBlock(_) | Kind::LancoolV150 => rec.fans,
            _ => 0,
        };
        let control = Control {
            fans: kind.fan_floor().filter(|_| fans > 0),
            pump: match kind {
                Kind::WaterBlock(wb) => Some(wb),
                _ => None,
            },
        };
        Ok(Self {
            kind,
            label: look.name,
            vendor: "Lian Li".into(),
            product: look.product,
            device_kind,
            model: look.model,
            per_fan: total,
            reversed: false,
            fans,
            named_fans: matches!(kind, Kind::WaterBlock(_)) && fans > 0,
            control,
            notes: vec![look.note],
        })
    }
}

/// Frames that came while the radio thread was busy (an upload takes up to about a
/// third of a second): device, frame and when it came, handed over in order once
/// it is free.
type Inbox = Vec<(usize, Vec<u8>, Instant)>;
/// The most frames kept waiting; older ones give way (sample-and-hold covers them).
const INBOX_MAX: usize = 64;

/// The radio and its thread, shared by a controller's devices.
struct Shared {
    radio: Mutex<Radio<Box<dyn Dongles>>>,
    inbox: Mutex<Inbox>,
    wake: Condvar,
    stop: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Radio<Box<dyn Dongles>>> {
        self.radio.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Owns the radio thread; the last device dropped stops it, which closes the
/// dongles.
struct Controller {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Controller {
    fn start(radio: Radio<Box<dyn Dongles>>) -> std::io::Result<Arc<Self>> {
        let shared = Arc::new(Shared {
            radio: Mutex::new(radio),
            inbox: Mutex::new(Vec::new()),
            wake: Condvar::new(),
            stop: AtomicBool::new(false),
        });
        let worker = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("lianli-wireless".into())
            .spawn(move || run(&worker))?;
        Ok(Arc::new(Self {
            shared,
            thread: Some(thread),
        }))
    }

    fn lock(&self) -> MutexGuard<'_, Radio<Box<dyn Dongles>>> {
        self.shared.lock()
    }

    fn wake(&self) {
        self.shared.wake.notify_one();
    }
}

impl Drop for Controller {
    fn drop(&mut self) {
        {
            // Set under the lock, so the thread can't miss it between its check
            // and its wait.
            let radio = self.lock();
            self.shared.stop.store(true, Ordering::Release);
            radio.let_go();
        }
        self.wake();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The radio thread. A panic in it would end the speed keep-alives and the
/// fans' full-speed fallback while the devices kept answering `Ok`: caught, it
/// gives the controller up instead, so every device's next call fails and the
/// device workers reopen it.
fn run(shared: &Shared) {
    let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serve(shared)))
    else {
        return;
    };
    let why = payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(no message)".into());
    tracing::error!("Lian Li wireless: the radio thread stopped: {why}");
    shared
        .lock()
        .give_up(format!("the radio thread stopped: {why}"));
}

/// Does what is due, then waits until the next thing is (or a device brings
/// work), until the controller is dropped.
fn serve(shared: &Shared) {
    let mut radio = shared.lock();
    while !shared.stop.load(Ordering::Acquire) {
        // Frames that came while it was busy, with the times they came.
        let waiting = std::mem::take(&mut *shared.inbox.lock().unwrap_or_else(|e| e.into_inner()));
        for (idx, raw, at) in waiting {
            radio.set_frame_at(idx, raw, at);
        }
        let next = radio.service(Instant::now());
        let wait = next
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(1));
        radio = shared
            .wake
            .wait_timeout(radio, wait)
            .map(|(g, _)| g)
            .unwrap_or_else(|e| e.into_inner().0);
    }
}

/// The drawing's variant: `"3 fans · receiver on the left"`, or `"3 fans"` when
/// the receiver's side doesn't matter (`right` is `None`).
fn variant(fans: usize, right: Option<bool>) -> String {
    let fans = format!("{fans} fan{}", if fans == 1 { "" } else { "s" });
    match right {
        Some(right) => format!("{fans} · receiver on the {}", if right { "right" } else { "left" }),
        None => fans,
    }
}

/// The drawing and zones of a cluster of `fans` SL-INF Wireless fans, left to
/// right.
fn cluster_model(fans: u8, right: bool) -> Model {
    let n = usize::from(fans.clamp(1, 4));
    let mut b = ModelBuilder::new(
        SL_INF_WIRELESS_120,
        [n as f32 * sl_inf_wireless::WIDTH, sl_inf_wireless::HEIGHT],
    );
    b.variant(variant(n, Some(right)));
    for f in 0..n {
        let x = f as f32 * sl_inf_wireless::WIDTH;
        let z = b.zone(sl_inf_wireless::zone(
            format!("Fan {}", f + 1),
            x,
            0.0,
            right,
        ));
        sl_inf_wireless::draw(&mut b, x, 0.0, z);
    }
    b.build()
}

/// The drawing and zones of a cluster of `fans` fans as component `def` describes
/// them, left to right, each mirrored when `mirrored`; `right` is the receiver's
/// side, for the variant, when it matters.
fn component_model(def: &ComponentDef, fans: u8, mirrored: bool, right: Option<bool>) -> Model {
    let n = usize::from(fans.clamp(1, 4));
    let [w, h] = def.size_mm;
    let mut b = ModelBuilder::new(&def.id, [n as f32 * w, h]);
    b.variant(variant(n, right));
    for f in 0..n {
        let x = f as f32 * w;
        let z = b.zone(def.zone(format!("Fan {}", f + 1), x, 0.0, mirrored));
        def.draw(&mut b, x, 0.0, z, mirrored);
    }
    let mut model = b.build();
    // Not in Candela's catalogue: the component says what it is.
    model.drawing.product.name = def.name.clone();
    model.drawing.product.vendor = Some(def.vendor.trim())
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    model
}

/// `fans` fans of type `code` as Candela's own layout has them, for the driver of the
/// same fans on their own USB cable: the layout's id, and the drawing with its zones.
pub(crate) fn fan_model(code: u8, fans: u8, right: bool) -> Option<(String, Model)> {
    let def = layouts::fan_component(code)?;
    let family = Family::of(code);
    let side = family.reversed_on_the_right().then_some(right);
    let model = component_model(&def, fans, family.mirrored(right), side);
    Some((def.id.clone(), model))
}

/// A frame for fans of `family` with Candela's own layout, as the wire wants it.
pub(crate) fn fan_bytes(family: Family, colors: &[Rgb], right: bool) -> Vec<u8> {
    let per_fan = family.leds_per_fan().unwrap_or(colors.len());
    if family == Family::SlFlex {
        return protocol::sl_flex_bytes(colors, per_fan);
    }
    protocol::frame_bytes(colors, per_fan, right && family.reversed_on_the_right())
}

/// One wireless device under Candela's control.
struct WirelessDevice {
    ctl: Arc<Controller>,
    idx: usize,
    /// Its RF address, as the receiver's device list names it.
    mac: Mac,
    info: DeviceInfo,
    plan: Plan,
    fps: f32,
    /// The last frame handed to the radio (wire order).
    last: Option<Vec<u8>>,
    /// What [`Device::playback`] said last, for when the radio is busy.
    playback: Mutex<Option<Playback>>,
    /// What [`Device::warning`] said last, likewise.
    warning: Mutex<Option<String>>,
    /// The "Put it back" option (see [`OPT_PUT_BACK`]).
    put_back: bool,
}

impl WirelessDevice {
    fn new(
        ctl: Arc<Controller>,
        idx: usize,
        rec: &Record,
        location: &str,
        channel: u8,
        fps: f32,
        plan: Plan,
    ) -> Self {
        let tail = mac_text(&rec.mac)[9..].to_string();
        let name = if plan.named_fans {
            let fans = plan.fans;
            format!("{} · {fans} fan{} (…{tail})", plan.label, if fans == 1 { "" } else { "s" })
        } else {
            format!("{} (…{tail})", plan.label)
        };
        let info = DeviceInfo {
            // The device's own RF address: stable across runs and re-pairing.
            id: format!(
                "{DRIVER}:{}",
                rec.mac
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            ),
            name,
            vendor: plan.vendor.clone(),
            kind: plan.device_kind,
            driver: DRIVER.into(),
            location: if rec.valid_address() && rec.channel == channel {
                format!("{location} · RF channel {channel} · receiver slot {}", rec.rx)
            } else {
                format!("{location} · RF channel {channel}")
            },
            serial: Some(mac_text(&rec.mac)),
            firmware: None,
            product: Some(plan.product.clone()),
        };
        Self {
            ctl,
            idx,
            mac: rec.mac,
            info,
            plan,
            fps,
            last: None,
            playback: Mutex::new(None),
            warning: Mutex::new(None),
            put_back: true,
        }
    }

    fn check(&self, radio: &Radio<Box<dyn Dongles>>) -> DeviceResult<()> {
        radio.failure().map_or(Ok(()), Err)
    }

    /// A frame of colours as the wire wants it.
    fn wire(&self, colors: &[Rgb]) -> Vec<u8> {
        if self.plan.kind == Kind::Fans(Family::SlFlex) {
            return protocol::sl_flex_bytes(colors, self.plan.per_fan);
        }
        protocol::frame_bytes(colors, self.plan.per_fan, self.plan.reversed)
    }

    /// What its capabilities say about its fans' speed.
    fn fan_note(&self) -> Option<String> {
        if let Some(floor) = self.plan.control.fans {
            let whose = match self.plan.kind {
                Kind::Fans(Family::SlInf) => "L-Connect's minimum",
                Kind::Fans(Family::P28V2) => "L-Connect's minimum is 8",
                Kind::Fans(f) if f.described() => "L-Connect's and lian-li-linux's minimum for these fans",
                _ => "lian-li-linux's minimum for these fans",
            };
            return Some(format!(
                "Fan speed (the Fans channel): nothing is sent until you choose a mode in Fan control; \
                 then {floor} % at least ({whose}, never 0). Handing it back to the motherboard only stops \
                 Candela's speed commands: Candela sends these fans no motherboard mode. The speed shown \
                 is the slowest fan's."
            ));
        }
        match self.plan.kind {
            Kind::Fans(_) => Some(
                "Fan speed is left alone: the lowest safe duty of this fan type is not known, so these \
                 run as they do without software."
                    .into(),
            ),
            Kind::Lancool217 => Some(
                "Fan speed is left alone: Candela drives this case's lighting only, as lian-li-linux does."
                    .into(),
            ),
            Kind::WaterBlock(_) | Kind::LancoolV150 => {
                Some("Fan speed: no fans report to it, so it has no Fans channel.".into())
            }
            Kind::Strimer(_) | Kind::ScreenRing | Kind::Unknown(_) => None,
        }
    }
}

impl Device for WirelessDevice {
    fn facts(&self) -> candela_core::Facts {
        // A water block reads its coolant; fans have none. All of them talk through
        // their own receiver.
        let coolant = matches!(self.plan.kind, Kind::WaterBlock(_));
        candela_core::Facts { coolant, link: Some(candela_core::Link::Receiver) }
    }

    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.plan.model.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        Some(self.plan.model.drawing.clone())
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::live(FEED_FPS)
            // Called when no frame came: reports a lost controller promptly.
            .with_keepalive(Duration::from_secs(2))
            .with_note(format!(
                "Wireless: lighting that repeats (a wave, breathing, a colour cycle) is uploaded once \
                 as a loop the device plays smoothly on its own, as soon as it starts; fire, plasma \
                 and twinkling as a seamless loop of a few seconds of them. Other lighting (sound, \
                 the screen, sensor values, game flashes) goes out as radio uploads, evenly paced, \
                 about {} a second here (the controller manages about {TOTAL_FPS} a second for all \
                 its devices).",
                self.fps.round()
            ))
            .with_note(
                "Pairing stays with L-Connect: Candela drives the devices already bound to this \
                 controller and never binds new ones, unbinds them or moves them elsewhere. The one \
                 exception is putting a device back that reports another channel or receiver slot (the \
                 Put it back option, on by default): nothing of that is saved on it. L-Connect must not \
                 run at the same time.",
            )
            .with_note(
                "Nothing is saved on the device: when Candela stops it keeps the last colours until \
                 L-Connect runs again or it loses power.",
            );
        for note in &self.plan.notes {
            caps = caps.with_note(note.clone());
        }
        if let Some(note) = self.fan_note() {
            caps = caps.with_note(note);
        }
        if let Some(wb) = self.plan.control.pump {
            caps = caps.with_note(format!(
                "Pump (the Pump channel): nothing is sent until you choose a mode in Fan control; then a \
                 share of its top speed of {} rpm, {} % at least ({PUMP_LOWEST_RPM} rpm, the slowest \
                 lian-li-linux runs it), at once when it changes and every second. Its message also \
                 carries the cooler's screen settings, which Candela doesn't drive: it sends \
                 lian-li-linux's defaults (the first theme, brightness 80, white text, no rotation, no \
                 CPU or GPU figures), so they replace L-Connect's while Candela drives the pump. \
                 Handing it back only stops Candela's pump messages. The coolant temperature is a \
                 sensor.",
                wb.top_rpm(),
                wb.pump_floor()
            ));
        }
        if self.plan.kind.untested() {
            caps = caps.with_note(
                "Not yet tested on this device by lian-li-linux either, whose code this support comes \
                 from.",
            );
        }
        if matches!(self.plan.kind, Kind::Fans(f) if f.described()) {
            caps = caps.with_note("Not yet tested on these fans.");
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        let mut radio = self.ctl.lock();
        self.check(&radio)?;
        radio.start(self.idx);
        self.last = None;
        drop(radio);
        self.ctl.wake();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let total = self.total_leds();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!(
                "expected {total} colours, got {}",
                colors.len()
            )));
        }
        let raw = self.wire(colors);
        if self.last.as_ref() == Some(&raw) {
            return Ok(());
        }
        let now = Instant::now();
        // The radio thread may be in the middle of an upload: then the frame waits
        // in the inbox (with its time, for the loop search) instead of this thread.
        let hand_over = |radio: &mut Radio<Box<dyn Dongles>>| {
            // Older frames still waiting go first, so they arrive in order.
            let waiting = std::mem::take(&mut *self.ctl.shared.inbox.lock().unwrap_or_else(|e| e.into_inner()));
            for (idx, raw, at) in waiting {
                radio.set_frame_at(idx, raw, at);
            }
        };
        match self.ctl.shared.radio.try_lock() {
            Ok(mut radio) => {
                self.check(&radio)?;
                hand_over(&mut radio);
                radio.set_frame_at(self.idx, raw.clone(), now);
            }
            Err(std::sync::TryLockError::Poisoned(e)) => {
                let mut radio = e.into_inner();
                self.check(&radio)?;
                hand_over(&mut radio);
                radio.set_frame_at(self.idx, raw.clone(), now);
            }
            Err(std::sync::TryLockError::WouldBlock) => {
                let mut inbox = self.ctl.shared.inbox.lock().unwrap_or_else(|e| e.into_inner());
                if inbox.len() >= INBOX_MAX {
                    inbox.remove(0);
                }
                inbox.push((self.idx, raw.clone(), now));
            }
        }
        self.last = Some(raw);
        self.ctl.wake();
        Ok(())
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.check(&self.ctl.lock())
    }

    /// None from the service: the radio reads which lighting the device runs and
    /// uploads it again by itself until it reports it, and refreshes a still
    /// frame by itself (see `radio.rs`).
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn plays_cycles(&self) -> bool {
        true
    }

    fn offer_cycle(&mut self, cycle: Result<LightCycle, String>) -> DeviceResult<()> {
        let total = self.total_leds();
        let offer = cycle.and_then(|c| {
            if c.frames.iter().any(|f| f.len() != total) {
                return Err("the lighting changed its LED count".to_string());
            }
            let frames = c.frames.iter().map(|f| self.wire(f).as_slice().into()).collect();
            if c.exact {
                return Ok(live_loop::Cycle::exact(frames, c.start, c.period));
            }
            let wired = |frames: &[Vec<Rgb>]| frames.iter().filter(|f| f.len() == total).map(|f| self.wire(f).as_slice().into()).collect();
            let starts = live_loop::Starts { unfaded: wired(&c.unfaded), shortest: wired(&c.shortest) };
            // Thinned out to fit the device's memory here, not on the radio's thread.
            live_loop::Cycle::seamless(frames, starts, c.period, c.lap).ok_or_else(|| "a loop of it doesn't fit in the device's memory".to_string())
        });
        let mut radio = self.ctl.lock();
        self.check(&radio)?;
        radio.offer_cycle(self.idx, offer, Instant::now());
        *self.playback.lock().unwrap_or_else(|e| e.into_inner()) = Some(radio.playback(self.idx, Instant::now()));
        drop(radio);
        self.ctl.wake();
        Ok(())
    }

    fn playback(&self) -> Option<Playback> {
        let mut last = self.playback.lock().unwrap_or_else(|e| e.into_inner());
        // The radio thread may be in the middle of an upload: then the last answer.
        if let Ok(radio) = self.ctl.shared.radio.try_lock() {
            *last = Some(radio.playback(self.idx, Instant::now()));
        }
        last.clone()
    }

    fn options(&self) -> Vec<DeviceOption> {
        vec![DeviceOption::boolean(OPT_PUT_BACK, "Put it back", PUT_BACK_HELP, self.put_back, true)]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if key != OPT_PUT_BACK {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        }
        let option = self.options().into_iter().find(|o| o.key == key);
        let on = option
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?
            .check(value)?
            .as_bool()
            .unwrap_or(true);
        self.put_back = on;
        let mut radio = self.ctl.lock();
        radio.set_put_back(self.idx, on);
        drop(radio);
        self.ctl.wake();
        Ok(())
    }

    fn warning(&self) -> Option<String> {
        let mut last = self.warning.lock().unwrap_or_else(|e| e.into_inner());
        // The radio thread may be in the middle of an upload: then the last answer.
        if let Ok(radio) = self.ctl.shared.radio.try_lock() {
            *last = radio.warning(self.idx, Instant::now());
        }
        last.clone()
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        // Handed back they would only stop being refreshed, which also ends the
        // radio's own full-speed fallback: nothing takes over. A duty goes out at once
        // to a cluster that is heard, and a release fails until it has: the emergency
        // service rescues them with one set
        // (`the_emergency_service_rescues_fans_and_pump_with_one_set`).
        let fans = self.plan.control.fans.map(|floor| {
            FanChannel::fan(FAN_CHANNEL, "Fans", self.plan.fans)
                .with_min_duty(f32::from(floor))
                .without_hand_back()
                .rescued_by_one_set()
                .kept_steady()
        });
        let pump = self.plan.control.pump.map(|wb| {
            FanChannel::pump(PUMP_CHANNEL, "Pump", wb.pump_floor()).without_hand_back().rescued_by_one_set()
        });
        fans.into_iter().chain(pump).collect()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        if channel != FAN_CHANNEL && channel != PUMP_CHANNEL {
            return Err(DeviceError::Unsupported(format!(
                "no fan channel {channel}"
            )));
        }
        // Without its control the radio refuses a duty; handing back and releasing
        // send nothing either way.
        let mut radio = self.ctl.lock();
        self.check(&radio)?;
        let now = Instant::now();
        let r = if channel == PUMP_CHANNEL {
            radio.set_pump(self.idx, set, now)
        } else {
            radio.set_speed(self.idx, set, now)
        };
        drop(radio);
        self.ctl.wake();
        r
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        let control = self.plan.control;
        if control.fans.is_none() && control.pump.is_none() {
            return Vec::new();
        }
        let radio = self.ctl.lock();
        let now = Instant::now();
        let mut out = Vec::new();
        if control.fans.is_some() {
            let (rpm, duty) = radio.reading(self.idx, now);
            out.push(FanReading::new(FAN_CHANNEL, rpm, duty));
        }
        if control.pump.is_some() {
            let (rpm, duty) = radio.pump_reading(self.idx, now);
            out.push(FanReading::new(PUMP_CHANNEL, rpm, duty));
        }
        out
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        if !matches!(self.plan.kind, Kind::WaterBlock(_)) {
            return Vec::new();
        }
        let coolant = self.ctl.lock().coolant(self.idx, Instant::now());
        coolant
            .map(|t| {
                SensorReading::new(
                    format!("{}/coolant", self.info.id),
                    self.info.name.clone(),
                    SensorKind::Temperature,
                    "Coolant",
                    f64::from(t),
                )
            })
            .into_iter()
            .collect()
    }

    fn detection(&self) -> Detection {
        Detection::READS
    }

    /// What the receiver's device list says of it, as last heard (a read the radio
    /// makes anyway; attached-device-detection.md 4.6): its fans and their type
    /// codes. Nothing is sent for it, and never the binding command.
    fn detect_attached(&mut self) -> DeviceResult<Attached> {
        let radio = self.ctl.lock();
        self.check(&radio)?;
        let heard = radio
            .table()
            .iter()
            .find(|h| h.rec.mac == self.mac)
            .map(|h| (h.rec.clone(), h.at.elapsed()));
        drop(radio);
        let Some((rec, ago)) = heard else {
            return Err(DeviceError::Protocol(
                "the receiver doesn't hear it right now: is it switched on?".into(),
            ));
        };
        let mut found = Attached::default();
        if rec.is_fan_group() {
            let n = usize::from(rec.fans);
            let mut devices: Vec<AttachedDevice> = Vec::new();
            for &code in &rec.fan_types[..n] {
                let family = Family::of(code);
                let (name, leds) = match family {
                    Family::Other => (format!("fan of type {code}"), None),
                    _ => (family.name().to_string(), family.leds_per_fan()),
                };
                match devices.last_mut() {
                    Some(last) if last.name == name && last.leds == leds => last.count += 1,
                    _ => devices.push(AttachedDevice::new(name, leds)),
                }
            }
            found.channels.push(AttachedChannel::of("Fans", devices));
            found.fans.push(AttachedFan::new("Fans", FanFound::Fan).counted(n));
            if rec.right {
                found.notes.push(
                    "Its receiver module is on the right of the cluster: the fans count from there."
                        .into(),
                );
            }
            if rec.fans != self.plan.fans {
                found.notes.push(
                    "This isn't what it reported when Candela opened it: turn it off and on again \
                     under Devices to light what it found."
                        .into(),
                );
            }
        } else {
            let leds = self.total_leds();
            found.channels.push(AttachedChannel::of(
                "Lighting",
                vec![AttachedDevice::new(self.plan.label.clone(), Some(leds))],
            ));
        }
        found.notes.push(format!(
            "As the receiver last heard it, {} s ago.",
            ago.as_secs()
        ));
        Ok(found)
    }

    fn sleep_lighting(&self) -> candela_core::SleepLighting {
        // Off and dimmed are frames for the radio, which may not get them out in time.
        candela_core::SleepLighting::off_and_dim().with_note(candela_core::sleep::NOTE_RADIO)
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.ctl.lock().stop(self.idx);
        self.last = None;
        Ok(())
    }
}

impl Drop for WirelessDevice {
    fn drop(&mut self) {
        let mut radio = self.ctl.lock();
        radio.stop(self.idx);
        let now = Instant::now();
        let _ = radio.set_speed(self.idx, FanSet::Release, now);
        let _ = radio.set_pump(self.idx, FanSet::Release, now);
    }
}

/// The cluster model for the tests of other modules.
#[cfg(test)]
pub(crate) fn test_model(fans: u8, right: bool) -> Model {
    cluster_model(fans, right)
}

/// Devices of a fake controller, for the tests of the FLEX fans' own USB cable: one for
/// each of `groups`, two TL FLEX fans bound to `master`.
#[cfg(test)]
pub(crate) fn test_devices(master: Mac, groups: &[Mac], reach: &'static Reach) -> Vec<Box<dyn Device>> {
    let record = |(i, mac): (usize, &Mac)| {
        let mut r = [0u8; protocol::RECORD_LEN];
        r[..6].copy_from_slice(mac);
        r[6..12].copy_from_slice(&master);
        (r[12], r[13], r[19], r[41]) = (8, i as u8 + 1, 2, protocol::RECORD_MARKER);
        r[24..26].fill(53);
        r
    };
    let fake = radio::fake::Fake::new(master, groups.iter().enumerate().map(record).collect());
    let (devices, notes) = open_clusters(Box::new(fake), "usb 1-4", reach);
    assert_eq!(devices.len(), groups.len(), "{notes:?}");
    devices
}

#[cfg(test)]
mod tests {
    use super::radio::fake::Fake;
    use super::*;
    use protocol::{Mac, NEVER_SENT, RECORD_LEN, RF_AIO_PARAMS, RF_CLOCK, RF_PWM, RF_SET_RGB, SL_INF_MIN_DUTY};

    const MASTER: Mac = [0xA0, 1, 2, 3, 4, 5];

    fn rec(mac: Mac, master: Mac, channel: u8, rx: u8, fans_raw: u8, kind: u8) -> [u8; RECORD_LEN] {
        let mut r = [0u8; RECORD_LEN];
        r[..6].copy_from_slice(&mac);
        r[6..12].copy_from_slice(&master);
        r[12] = channel;
        r[13] = rx;
        r[19] = fans_raw;
        r[24..28].copy_from_slice(&[kind; 4]);
        r[28..36].copy_from_slice(&[0x04, 0xB0, 0x04, 0xB0, 0x04, 0xB0, 0x04, 0xB0]);
        r[41] = protocol::RECORD_MARKER;
        r
    }

    /// A device of device type `device_type` bound here on channel 8, with these
    /// fan type bytes (a water block's fourth is its coolant) and slot speeds.
    fn dev(mac: Mac, rx: u8, device_type: u8, fans_raw: u8, types: [u8; 4], rpm: [u16; 4]) -> [u8; RECORD_LEN] {
        let mut r = rec(mac, MASTER, 8, rx, fans_raw, 0);
        r[18] = device_type;
        r[24..28].copy_from_slice(&types);
        for (i, v) in rpm.iter().enumerate() {
            r[28 + 2 * i..30 + 2 * i].copy_from_slice(&v.to_be_bytes());
        }
        r
    }

    fn open(records: Vec<[u8; RECORD_LEN]>) -> (Vec<Box<dyn Device>>, Vec<String>, Fake) {
        let fake = Fake::new(MASTER, records);
        let (devices, notes) = open_clusters(Box::new(fake.clone()), "usb 1-4", &REACH);
        (devices, notes, fake)
    }

    /// [`open`] with these components.
    fn open_with(
        set: &ComponentSet,
        records: Vec<[u8; RECORD_LEN]>,
    ) -> (Vec<Box<dyn Device>>, Vec<String>, Fake) {
        let fake = Fake::new(MASTER, records);
        let (devices, notes) = open_clusters_with(Box::new(fake.clone()), "usb 1-4", set, &REACH);
        (devices, notes, fake)
    }

    /// A fan for type `code`: a hub ring of `hub` LEDs, then a frame ring of `frame`.
    fn component(id: &str, name: &str, code: u8, hub: u16, frame: u16) -> ComponentDef {
        let json = serde_json::json!({
            "id": id, "name": name, "vendor": "Test", "size_mm": [120, 120],
            "groups": [
                { "name": "Hub", "shape": "ring", "count": hub, "center": [60, 60], "radius": 20 },
                { "name": "Frame", "shape": "ring", "count": frame, "center": [60, 60], "radius": 54 }
            ],
            "fits": [format!("lianli_wireless:{code}")]
        });
        ComponentDef::parse(&json.to_string()).unwrap()
    }

    fn with(defs: Vec<(ComponentDef, ComponentSource)>) -> ComponentSet {
        let mut set = ComponentSet::with_builtins();
        for (def, source) in defs {
            set.add(def, source);
        }
        set
    }

    /// The frame last uploaded to the device `mac`, as the wire has it.
    fn uploaded(fake: &Fake, mac: Mac) -> Option<Vec<u8>> {
        let frames: Vec<[u8; protocol::RF_DATA]> = fake
            .frames()
            .into_iter()
            .map(|f| f.2)
            .filter(|f| f[1] == RF_SET_RGB && f[2..8] == mac)
            .collect();
        let header = frames.iter().rev().find(|f| f[18] == 0)?;
        let len = u32::from_be_bytes(header[20..24].try_into().ok()?) as usize;
        let mut data = Vec::new();
        for i in 1..usize::from(header[19]) {
            let f = frames.iter().rev().find(|f| usize::from(f[18]) == i)?;
            data.extend_from_slice(&f[20..]);
        }
        data.truncate(len);
        tinyuz::decompress(&data, 1000).ok()
    }

    /// The RF frames of command `cmd` sent to `mac` so far.
    fn sent(fake: &Fake, cmd: u8, mac: Mac) -> Vec<[u8; protocol::RF_DATA]> {
        fake.frames()
            .into_iter()
            .map(|f| f.2)
            .filter(|f| f[1] == cmd && f[2..8] == mac)
            .collect()
    }

    /// No speed frame, flash commit or motherboard-sync command went out.
    fn no_speed_or_flash(fake: &Fake) -> bool {
        fake.frames().iter().all(|f| {
            ![RF_PWM, protocol::RF_SAVE_CONFIG, protocol::RF_MB_LIGHT_SYNC].contains(&f.2[1])
        })
    }

    /// Nothing but Candela's four RF commands went out, and none of those it
    /// never sends.
    fn only_candelas_commands(fake: &Fake) -> bool {
        fake.frames().iter().all(|f| {
            [RF_PWM, RF_CLOCK, RF_SET_RGB, RF_AIO_PARAMS].contains(&f.2[1]) && !NEVER_SENT.contains(&f.2[1])
        })
    }

    /// Waits until `f` holds (the radio thread works in the background).
    fn eventually(what: &str, mut f: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(30);
        while !f() {
            assert!(Instant::now() < until, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn zone_names(d: &dyn Device) -> Vec<String> {
        d.zones().iter().map(|z| z.name.clone()).collect()
    }

    #[test]
    fn supported_entries_are_the_transmitters() {
        assert_eq!(SUPPORTED.len(), 2);
        for (e, id) in SUPPORTED.iter().zip(protocol::TX_IDS) {
            assert_eq!((e.vid, e.pid), (id.0, Some(id.1)));
            assert!(e.experimental && e.driver == DRIVER && e.interface.is_none());
        }
    }

    #[test]
    fn detection_reports_what_the_receiver_heard_and_sends_nothing() {
        // Three SL-INF fans with the receiver on the right (raw count 13), and a
        // cluster of two fans of a type Candela has no layout for.
        let (mut devices, _, fake) = open(vec![
            rec([0x11; 6], MASTER, 8, 1, 13, 36),
            rec([0x12; 6], MASTER, 8, 2, 2, 200),
        ]);
        let d = &mut devices[0];
        assert_eq!(d.detection(), Detection::READS);
        let found = d.detect_attached().unwrap();
        assert_eq!(found.channels.len(), 1);
        assert_eq!(
            found.channels[0].devices,
            vec![AttachedDevice::new("UNI FAN SL-INF Wireless", Some(44)).times(3)]
        );
        assert_eq!(found.channels[0].leds, Some(132));
        assert_eq!((found.fans[0].found, found.fans[0].count), (FanFound::Fan, Some(3)));
        assert!(found.notes.iter().any(|n| n.contains("on the right")));
        assert!(found.notes.iter().any(|n| n.contains("last heard")));
        assert!(!found.notes.iter().any(|n| n.contains("off and on")));
        if let Some(other) = devices.get_mut(1) {
            let found = other.detect_attached().unwrap();
            assert_eq!(found.channels[0].devices, vec![AttachedDevice::new("fan of type 200", None).times(2)]);
        }
        assert!(fake.frames().iter().all(|f| f.2[2..8] != [0x11; 6]), "no RF frame for it");
    }

    #[test]
    fn each_bound_sl_inf_cluster_is_a_device() {
        let other_master = [0xB0, 0, 0, 0, 0, 1];
        // A device of a type no driver knows, not a fan group.
        let mut strange = rec([5; 6], MASTER, 8, 5, 1, 0);
        strange[18] = 99;
        let (devices, notes, _fake) = open(vec![
            rec([0x11, 0x22, 0x33, 0x44, 0x55, 0x66], MASTER, 8, 1, 3, 36),
            rec([2; 6], other_master, 8, 2, 4, 36),
            rec([3; 6], MASTER, 8, 3, 12, 38),
            rec([4; 6], MASTER, 8, 4, 2, 200),
            strange,
        ]);
        assert_eq!(devices.len(), 2, "{notes:?}");
        let d = &devices[0];
        let info = d.info();
        assert_eq!(info.id, "lianli_wireless:112233445566");
        assert_eq!(info.name, "SL-INF Wireless · 3 fans (…44:55:66)");
        assert_eq!(
            (info.vendor.as_str(), info.kind, info.driver.as_str()),
            ("Lian Li", DeviceKind::Fan, DRIVER)
        );
        assert_eq!(info.location, "usb 1-4 · RF channel 8 · receiver slot 1");
        assert_eq!(info.serial.as_deref(), Some("11:22:33:44:55:66"));
        assert_eq!(info.product.as_deref(), Some("lianli.sl_inf_wireless_120"));
        let zones = d.zones();
        assert_eq!(
            zones.iter().map(|z| z.name.as_str()).collect::<Vec<_>>(),
            ["Fan 1", "Fan 2", "Fan 3"]
        );
        assert!(zones.iter().all(|z| z.led_count == SL_INF_LEDS
            && z.product.as_deref() == Some("lianli.sl_inf_wireless_120")));
        assert_eq!(d.total_leds(), 132);
        let drawing = d.drawing().unwrap();
        assert_eq!(drawing.leds.len(), 132);
        assert_eq!(
            drawing.product.variant.as_deref(),
            Some("3 fans · receiver on the left")
        );
        // The right-attached pair: two fans, drawn mirrored.
        let right = &devices[1];
        assert_eq!(right.total_leds(), 88);
        assert_eq!(
            right.drawing().unwrap().product.variant.as_deref(),
            Some("2 fans · receiver on the right")
        );
        let ch = right.fan_channels();
        assert_eq!(ch.len(), 1);
        assert_eq!(
            (
                ch[0].id.as_str(),
                ch[0].fans,
                ch[0].min_duty,
                ch[0].can_stop
            ),
            ("fans", 2, 11.0, false)
        );
        // Two clusters share the controller's 6.6 uploads a second.
        assert_eq!(d.capabilities().output.max_fps(), Some(FEED_FPS));
        assert!(d.capabilities().notes.iter().any(|n| n.contains("about 3 a second")), "two clusters share the uploads");
        assert!(
            notes.iter().any(|n| n.contains("1 other wireless device")),
            "{notes:?}"
        );
        // Fans of a type no component describes: named, with what to do.
        assert!(
            notes.iter().any(|n| n.contains("04:04:04:04:04:04")
                && n.contains("fan type 200")
                && n.contains("lianli_wireless:200")
                && n.contains("Custom hardware")),
            "{notes:?}"
        );
    }

    #[test]
    fn mirrored_fans_follow_the_geometry() {
        let left = test_model(1, false);
        let right = test_model(1, true);
        let l = &left.drawing.leds;
        let r = &right.drawing.leds;
        // Hub ring LED 2 is at 3 o'clock on a left-attached fan, 9 o'clock mirrored.
        let w = sl_inf_wireless::WIDTH;
        assert!((l[2].x + r[2].x - w).abs() < 0.1, "{} {}", l[2].x, r[2].x);
    }

    #[test]
    fn the_demo_cluster_is_the_drivers_twin() {
        use candela_core::virtual_device::VirtualDevice;
        for (fans, right) in [(1, false), (3, false), (2, true), (4, true)] {
            let demo = VirtualDevice::wireless_cluster("w", "W", fans, right);
            let model = cluster_model(fans, right);
            assert_eq!(demo.zones(), &model.zones[..]);
            assert_eq!(demo.drawing().unwrap(), model.drawing);
            assert_eq!(
                demo.fan_channels(),
                [FanChannel::fan(FAN_CHANNEL, "Fans", fans)
                    .with_min_duty(f32::from(SL_INF_MIN_DUTY))
                    .without_hand_back()
                    .rescued_by_one_set()
                    .kept_steady()]
            );
        }
    }

    #[test]
    fn candelas_own_layout_is_unchanged() {
        let set = ComponentSet::with_builtins();
        let (mut devices, notes, fake) = open_with(
            &set,
            vec![
                rec([1; 6], MASTER, 8, 1, 2, 37),
                rec([2; 6], MASTER, 8, 2, 13, 39),
            ],
        );
        assert_eq!(devices.len(), 2, "{notes:?}");
        for (d, (fans, right)) in devices.iter().zip([(2, false), (3, true)]) {
            let model = cluster_model(fans, right);
            assert_eq!(d.zones(), &model.zones[..]);
            assert_eq!(d.drawing().unwrap(), model.drawing);
            assert_eq!(d.info().product.as_deref(), Some(SL_INF_WIRELESS_120));
            assert!(d.info().name.starts_with("SL-INF Wireless · "));
            assert_eq!(d.fan_channels().len(), 1);
            assert!(
                !d.capabilities()
                    .notes
                    .iter()
                    .any(|n| n.contains("LED layout"))
            );
        }
        let d = &mut devices[1];
        d.start().unwrap();
        let colors: Vec<Rgb> = (0..132).map(|i| Rgb::new(i as u8, 1, 2)).collect();
        d.write_frame(&colors).unwrap();
        eventually("the upload", || uploaded(&fake, [2; 6]).is_some());
        assert_eq!(
            uploaded(&fake, [2; 6]).unwrap(),
            protocol::frame_bytes(&colors, SL_INF_LEDS, true)
        );
    }

    #[test]
    fn a_component_lights_a_fan_type_candela_doesnt_know() {
        let def = component("test.duo_120", "Test Duo 120", 200, 8, 18);
        let set = with(vec![(def.clone(), ComponentSource::User)]);
        let (left_mac, right_mac) = ([0x21, 0, 0, 0, 0xAB, 0xCD], [0x22; 6]);
        let (mut devices, notes, fake) = open_with(
            &set,
            vec![
                rec(left_mac, MASTER, 8, 1, 2, 200),
                rec(right_mac, MASTER, 8, 2, 12, 200),
            ],
        );
        assert_eq!(devices.len(), 2, "{notes:?}");
        assert!(notes.is_empty(), "{notes:?}");
        let d = &devices[0];
        let info = d.info();
        assert_eq!(info.name, "Test Duo 120 · 2 fans (…00:ab:cd)");
        assert_eq!((info.vendor.as_str(), info.kind), ("Test", DeviceKind::Fan));
        assert_eq!(info.product.as_deref(), Some("test.duo_120"));
        assert_eq!(info.id, "lianli_wireless:21000000abcd");
        // A zone per fan, the component's LEDs and names.
        let zones = d.zones();
        assert_eq!(
            zones.iter().map(|z| z.name.as_str()).collect::<Vec<_>>(),
            ["Fan 1", "Fan 2"]
        );
        assert!(
            zones
                .iter()
                .all(|z| z.led_count == 26 && z.product.as_deref() == Some("test.duo_120"))
        );
        assert_eq!(
            (
                zones[1].led_names[0].as_str(),
                zones[1].led_names[8].as_str()
            ),
            ("Hub 1", "Frame 1")
        );
        assert_eq!(d.total_leds(), 52);
        let drawing = d.drawing().unwrap();
        assert_eq!(
            (
                drawing.product.id.as_str(),
                drawing.product.name.as_str(),
                drawing.product.vendor.as_deref()
            ),
            ("test.duo_120", "Test Duo 120", Some("Test"))
        );
        assert_eq!(
            drawing.product.variant.as_deref(),
            Some("2 fans · receiver on the left")
        );
        assert_eq!(drawing.size_mm, [240.0, 120.0]);
        // Fan 2 is fan 1 moved one fan to the right, both where the component has them.
        let p = def.positions(false);
        for (i, l) in drawing.leds.iter().enumerate() {
            let [x, y] = p[i % 26];
            let x = x + if i < 26 { 0.0 } else { 120.0 };
            assert!(
                (l.x - x).abs() < 0.01 && (l.y - y).abs() < 0.01,
                "LED {i}: {l:?}"
            );
        }
        // The receiver on the right mirrors every fan.
        let right = devices[1].drawing().unwrap();
        assert_eq!(
            right.product.variant.as_deref(),
            Some("2 fans · receiver on the right")
        );
        assert!(
            (drawing.leds[2].x + right.leds[2].x - 120.0).abs() < 0.01,
            "hub LED 3 at 3 o'clock, mirrored at 9"
        );
        // Lighting only: no fan channel, no speed.
        assert!(d.fan_channels().is_empty());
        let caps = d.capabilities();
        assert!(
            caps.notes.iter().any(|n| n.contains("test.duo_120")),
            "{:?}",
            caps.notes
        );
        assert!(
            caps.notes
                .iter()
                .any(|n| n.contains("Fan speed is left alone")),
            "{:?}",
            caps.notes
        );
        assert!(
            !caps.notes.iter().any(|n| n.contains("Fans channel")),
            "{:?}",
            caps.notes
        );
        // The right-attached cluster's frame: the fans swap on the wire, 26 LEDs each.
        let d = &mut devices[1];
        d.start().unwrap();
        assert!(matches!(
            d.set_fan(FAN_CHANNEL, FanSet::Duty(60.0)),
            Err(DeviceError::Unsupported(_))
        ));
        assert!(matches!(
            d.set_fan(PUMP_CHANNEL, FanSet::Duty(60.0)),
            Err(DeviceError::Unsupported(_))
        ));
        d.set_fan(FAN_CHANNEL, FanSet::Hardware).unwrap();
        assert!(d.fan_readings().is_empty());
        assert!(d.sensor_readings().is_empty());
        assert!(
            d.write_frame(&[Rgb::WHITE; 88]).is_err(),
            "frames have the component's size"
        );
        let colors: Vec<Rgb> = (0..52).map(|i| Rgb::new(i as u8, 7, 9)).collect();
        d.write_frame(&colors).unwrap();
        eventually("the upload", || uploaded(&fake, right_mac).is_some());
        let raw = uploaded(&fake, right_mac).unwrap();
        assert_eq!(raw, protocol::frame_bytes(&colors, 26, true));
        assert_eq!((raw[0], raw[25 * 3], raw[26 * 3]), (26, 51, 0));
        // A while later: still no speed (not even the keepalive), never a flash write.
        std::thread::sleep(Duration::from_millis(1200));
        assert!(no_speed_or_flash(&fake));
    }

    #[test]
    fn a_users_layout_for_sl_inf_fans_keeps_their_fan_channel() {
        let mine = component("mine.sl_inf_fixed", "My SL-INF Wireless", 36, 8, 36);
        let set = with(vec![(mine, ComponentSource::User)]);
        let (mut devices, notes, fake) = open_with(
            &set,
            vec![
                rec([1; 6], MASTER, 8, 1, 2, 36),
                rec([2; 6], MASTER, 8, 2, 1, 37),
            ],
        );
        assert_eq!(devices.len(), 2, "{notes:?}");
        // Code 36: the user's layout, still with the SL-INF fan channel.
        let d = &devices[0];
        assert_eq!(d.info().name, "My SL-INF Wireless · 2 fans (…01:01:01)");
        assert_eq!(d.info().product.as_deref(), Some("mine.sl_inf_fixed"));
        assert_eq!(d.zones()[0].led_names[8], "Frame 1");
        assert_eq!(d.drawing().unwrap().product.id, "mine.sl_inf_fixed");
        assert_eq!(
            d.fan_channels(),
            [FanChannel::fan(FAN_CHANNEL, "Fans", 2)
                .with_min_duty(f32::from(SL_INF_MIN_DUTY))
                .without_hand_back()
                .rescued_by_one_set()
                .kept_steady()]
        );
        // Code 37, which the user's doesn't fit: Candela's own.
        assert_eq!(
            devices[1].info().product.as_deref(),
            Some(SL_INF_WIRELESS_120)
        );
        assert_eq!(
            devices[1].drawing().unwrap(),
            cluster_model(1, false).drawing
        );
        let d = &mut devices[0];
        d.start().unwrap();
        d.set_fan(FAN_CHANNEL, FanSet::Duty(5.0)).unwrap();
        let pwm = fake
            .frames()
            .into_iter()
            .find(|f| f.2[1] == RF_PWM)
            .unwrap()
            .2;
        assert_eq!(&pwm[16..21], &[1, 28, 28, 0, 0], "L-Connect's floor");
        assert_eq!(d.fan_readings()[0].duty, Some(11.0));
    }

    #[test]
    fn tl_sl_v3_and_cl_fans_are_lit_and_driven_with_their_own_floors() {
        let set = ComponentSet::with_builtins();
        let macs: [Mac; 5] = [[0x51; 6], [0x52; 6], [0x53; 6], [0x54; 6], [0x55; 6]];
        let (mut devices, notes, fake) = open_with(
            &set,
            vec![
                rec(macs[0], MASTER, 8, 1, 3, 28),
                rec(macs[1], MASTER, 8, 2, 2, 27),
                rec(macs[2], MASTER, 8, 3, 1, 20),
                rec(macs[3], MASTER, 8, 4, 4, 24),
                // CL fans with the receiver on the right: in order on the wire.
                rec(macs[4], MASTER, 8, 5, 13, 41),
            ],
        );
        assert_eq!(devices.len(), 5, "{notes:?}");
        assert!(notes.is_empty(), "{notes:?}");
        let expect = [
            ("UNI FAN TL Wireless · 3 fans (…51:51:51)", "lianli.tl_wireless", 78, 11.0, "3 fans"),
            ("UNI FAN TL Wireless LCD · 2 fans (…52:52:52)", "lianli.tl_wireless", 52, 10.0, "2 fans"),
            ("UNI FAN SL V3 Wireless · 1 fan (…53:53:53)", "lianli.sl_v3_wireless", 40, 14.0, "1 fan"),
            ("UNI FAN SL V3 Wireless LCD · 4 fans (…54:54:54)", "lianli.sl_v3_wireless", 160, 14.0, "4 fans"),
            ("UNI FAN CL Wireless · 3 fans (…55:55:55)", "lianli.cl_wireless", 72, 10.0, "3 fans"),
        ];
        for (d, (name, product, leds, floor, variant)) in devices.iter().zip(expect) {
            let info = d.info();
            assert_eq!((info.name.as_str(), info.product.as_deref(), info.kind), (name, Some(product), DeviceKind::Fan));
            assert_eq!(d.total_leds(), leds, "{name}");
            assert_eq!(d.drawing().unwrap().product.variant.as_deref(), Some(variant), "{name}");
            let ch = d.fan_channels();
            assert_eq!(ch.len(), 1, "{name}");
            assert_eq!((ch[0].id.as_str(), ch[0].min_duty, ch[0].can_hand_back), ("fans", floor, false), "{name}");
            let caps = d.capabilities().notes;
            assert!(caps.iter().any(|n| n.contains("Fans channel") && n.contains("lian-li-linux's minimum")), "{caps:?}");
            assert!(caps.iter().any(|n| n.contains(&format!("({product})"))), "{caps:?}");
            assert_eq!(caps.iter().any(|n| n.contains("Not yet tested")), name.contains("CL"), "{name}");
        }
        // SL V3 fans: nothing below their 14 % (PWM 35).
        devices[2].set_fan(FAN_CHANNEL, FanSet::Duty(5.0)).unwrap();
        assert_eq!(sent(&fake, RF_PWM, macs[2])[0][17..21], [35, 0, 0, 0]);
        // CL fans: 60 % is PWM 153, which their filter sends as 152.
        devices[4].set_fan(FAN_CHANNEL, FanSet::Duty(60.0)).unwrap();
        assert_eq!(sent(&fake, RF_PWM, macs[4])[0][17..21], [152, 152, 152, 0]);
        assert_eq!(devices[4].fan_readings(), [FanReading::new(FAN_CHANNEL, Some(0x4B0), Some(60.0))]);
        // The CL cluster's frame goes out in order, whatever side its receiver is on.
        let d = &mut devices[4];
        d.start().unwrap();
        let colors: Vec<Rgb> = (0..72).map(|i| Rgb::new(i as u8, 3, 4)).collect();
        d.write_frame(&colors).unwrap();
        eventually("the upload", || uploaded(&fake, macs[4]).is_some());
        assert_eq!(uploaded(&fake, macs[4]).unwrap(), protocol::frame_bytes(&colors, 72, false));
        assert!(only_candelas_commands(&fake));
        // A component of the user's for TL fans replaces the driver's.
        let set = with(vec![(component("mine.tl", "My TL", 28, 8, 18), ComponentSource::User)]);
        let (devices, notes, _fake) = open_with(&set, vec![rec(macs[0], MASTER, 8, 1, 3, 28)]);
        assert_eq!(devices.len(), 1, "{notes:?}");
        assert_eq!(devices[0].info().name, "My TL · 3 fans (…51:51:51)");
        assert_eq!(devices[0].info().product.as_deref(), Some("mine.tl"));
        assert_eq!(devices[0].fan_channels()[0].min_duty, 11.0, "the floor goes by the fans' type");
    }

    /// A file with the id of Candela's own layout (one installed before they were
    /// built in) is the user's: used in its place, and gone with it.
    #[test]
    fn a_users_file_takes_the_place_of_candelas_layout() {
        let tl = |id: &str, code: u8| ComponentDef { id: id.into(), ..component("x.tl", "My TL", code, 8, 18) };
        let set = with(vec![(tl("lianli.tl_wireless", 28), ComponentSource::User)]);
        assert_eq!(set.iter().filter(|r| r.def.id == "lianli.tl_wireless").count(), 1);
        let records = || vec![rec([1; 6], MASTER, 8, 1, 3, 28), rec([2; 6], MASTER, 8, 2, 1, 32)];
        let (devices, notes, _fake) = open_with(&set, records());
        assert_eq!(devices.len(), 2, "{notes:?}");
        assert_eq!(devices[0].info().name, "My TL · 3 fans (…01:01:01)");
        // A type the file doesn't fit keeps Candela's.
        assert_eq!(devices[1].info().name, "UNI FAN TL Wireless LCD · 1 fan (…02:02:02)");
        assert_eq!(devices[1].zones()[0].led_names[0], "Top left corner 1");
    }

    #[test]
    fn flex_and_p28_fans_are_lit_and_driven_with_their_own_floors() {
        let macs: [Mac; 6] = [[0x61; 6], [0x62; 6], [0x63; 6], [0x64; 6], [0x65; 6], [0x66; 6]];
        let (mut devices, notes, fake) = open(vec![
            rec(macs[0], MASTER, 8, 1, 3, 53),
            rec(macs[1], MASTER, 8, 2, 2, 43),
            rec(macs[2], MASTER, 8, 3, 12, 50),
            rec(macs[3], MASTER, 8, 4, 12, 59),
            rec(macs[4], MASTER, 8, 5, 1, 127),
            rec(macs[5], MASTER, 8, 6, 4, 63),
        ]);
        assert_eq!(devices.len(), 6, "{notes:?}");
        assert!(notes.is_empty(), "{notes:?}");
        // Name, product, LEDs, floor, and the PWM byte that floor is.
        let expect = [
            ("UNI FAN TL FLEX · 3 fans (…61:61:61)", "lianli.tl_v3_wireless", 78, 11.0, 28),
            ("UNI FAN SL-INF LCD FLEX · 2 fans (…62:62:62)", "lianli.sl_inf_v3_wireless", 88, 10.0, 25),
            ("UNI FAN SL-INF FLEX · 2 fans (…63:63:63)", "lianli.sl_inf_v3_wireless", 88, 10.0, 25),
            ("UNI FAN SL FLEX · 2 fans (…64:64:64)", "lianli.sl_v4_wireless", 52, 14.0, 35),
            ("UNI FAN CL FLEX · 1 fan (…65:65:65)", "lianli.cl_v2_wireless", 24, 10.0, 25),
            ("UNI FAN P28 V2 · 4 fans (…66:66:66)", "lianli.p28_v2_wireless", 36, 10.0, 25),
        ];
        for (i, (name, product, leds, floor, pwm)) in expect.into_iter().enumerate() {
            let d = &mut devices[i];
            assert_eq!((d.info().name.as_str(), d.info().product.as_deref()), (name, Some(product)));
            assert_eq!(d.total_leds(), leds, "{name}");
            assert_eq!(d.fan_channels()[0].min_duty, floor, "{name}");
            let caps = d.capabilities().notes;
            assert!(caps.iter().any(|n| n.contains("Not yet tested")), "{name}: {caps:?}");
            // Asked for a stop: the floor, on the fans there are.
            d.set_fan(FAN_CHANNEL, FanSet::Duty(0.0)).unwrap();
            let slots = sent(&fake, RF_PWM, macs[i])[0][17..21].to_vec();
            assert!(slots.iter().all(|&p| p == pwm || p == 0) && slots.contains(&pwm), "{name}: {slots:?}");
        }
        // The CL's filter holds for the CL FLEX.
        devices[4].set_fan(FAN_CHANNEL, FanSet::Duty(60.0)).unwrap();
        assert_eq!(sent(&fake, RF_PWM, macs[4]).last().unwrap()[17..21], [152, 0, 0, 0]);
        // SL-INF FLEX: drawn mirrored with the receiver on the left, not on the right.
        let (left, right) = (devices[1].drawing().unwrap(), devices[2].drawing().unwrap());
        assert_eq!(left.product.variant.as_deref(), Some("2 fans · receiver on the left"));
        assert!(left.leds[2].x < left.leds[0].x && right.leds[2].x > right.leds[0].x);
        // Its fans run right to left on the wire with the receiver on the right.
        let colors: Vec<Rgb> = (0..88).map(|i| Rgb::new(i as u8, 1, 2)).collect();
        devices[2].start().unwrap();
        devices[2].write_frame(&colors).unwrap();
        eventually("the upload", || uploaded(&fake, macs[2]).is_some());
        assert_eq!(uploaded(&fake, macs[2]).unwrap(), protocol::frame_bytes(&colors, 44, true));
        // SL FLEX: two fans' 26 colours in order, the last fan's again, then black,
        // 52 LEDs a fan in all, whatever side its receiver is on.
        let colors: Vec<Rgb> = (0..52).map(|i| Rgb::new(i as u8, 3, 4)).collect();
        devices[3].start().unwrap();
        devices[3].write_frame(&colors).unwrap();
        eventually("the upload", || uploaded(&fake, macs[3]).is_some());
        let raw = uploaded(&fake, macs[3]).unwrap();
        let red: Vec<u8> = raw.chunks(3).map(|c| c[0]).collect();
        assert_eq!(red.len(), 104);
        assert!(red[..52].iter().enumerate().all(|(i, &v)| usize::from(v) == i));
        assert_eq!(red[52..78], red[26..52]);
        assert!(raw[78 * 3..].iter().all(|&b| b == 0));
        assert!(only_candelas_commands(&fake));
    }

    #[test]
    fn sl_flex_leds_stay_within_their_current() {
        let raw = protocol::sl_flex_bytes(&[Rgb::WHITE; 26], 26);
        assert_eq!(raw.len(), 156);
        assert!(raw.iter().all(|&v| v == 200));
        let raw = protocol::sl_flex_bytes(&[Rgb::new(255, 255, 90); 26], 26);
        assert_eq!(raw[..3], [255, 255, 90], "600 in all is as sent");
        // The older 52-LED component: the first 26 of each fan.
        let colors: Vec<Rgb> = (0..104).map(|i| Rgb::new(i as u8, 0, 0)).collect();
        let raw = protocol::sl_flex_bytes(&colors, 52);
        assert_eq!((raw.len(), raw[25 * 3], raw[26 * 3], raw[52 * 3]), (312, 25, 52, 52));
        assert!(protocol::sl_flex_bytes(&[], 26).is_empty());
    }

    /// What the HydroShift II's cable driver asks: only a device Candela's radio
    /// reaches counts, whatever controller it is bound to.
    #[test]
    fn the_cable_asks_whether_the_radio_drives_a_cooler() {
        let cooler: Mac = [0xC0, 0x01, 0xE5, 0x00, 0x7A, 0x11];
        assert_eq!(driven_by_radio(&cooler), None);
        REACH.driven(cooler, Instant::now());
        assert!(driven_by_radio(&cooler).is_some_and(|why| why.contains("L-Wireless")));
        assert_eq!(driven_by_radio(&[0xC0, 0x01, 0xE5, 0x00, 0x7A, 0x12]), None);
        REACH.stopped(&cooler);
        assert_eq!(driven_by_radio(&cooler), None);
    }

    #[test]
    fn a_hydroshift_is_a_cooler_with_its_pump_fans_and_coolant() {
        let mac = [0x31; 6];
        let (mut devices, notes, fake) = open(vec![
            dev(mac, 1, 11, 3, [41, 41, 41, 33], [1200, 1210, 1190, 2400]),
            dev([0x32; 6], 2, 10, 0, [0; 4], [0, 0, 0, 2000]),
        ]);
        assert_eq!(devices.len(), 2, "{notes:?}");
        assert!(notes.is_empty(), "{notes:?}");
        let d = &mut devices[0];
        let info = d.info().clone();
        assert_eq!(info.name, "HydroShift II LCD-S Wireless · 3 fans (…31:31:31)");
        assert_eq!((info.kind, info.vendor.as_str()), (DeviceKind::Cooler, "Lian Li"));
        assert_eq!(info.product.as_deref(), Some("lianli.hydroshift2_lcd_s_wireless"));
        assert_eq!(zone_names(&**d), ["Pump Head", "Fan 1", "Fan 2", "Fan 3"]);
        assert_eq!(d.total_leds(), 96);
        assert_eq!(
            d.fan_channels(),
            [
                FanChannel::fan(FAN_CHANNEL, "Fans", 3).with_min_duty(10.0).without_hand_back().rescued_by_one_set().kept_steady(),
                FanChannel::pump(PUMP_CHANNEL, "Pump", 50.0).without_hand_back().rescued_by_one_set(),
            ]
        );
        let caps = d.capabilities().notes;
        assert!(caps.iter().any(|n| n.contains("Pump channel") && n.contains("brightness 80")), "{caps:?}");
        assert!(!caps.iter().any(|n| n.contains("Not yet tested")), "lian-li-linux tested it");
        // Nothing for the pump or fans until the service sets them.
        assert_eq!(
            d.fan_readings(),
            [FanReading::new(FAN_CHANNEL, Some(1190), None), FanReading::new(PUMP_CHANNEL, Some(2400), None)]
        );
        assert!(sent(&fake, RF_AIO_PARAMS, mac).is_empty());
        // 75 % of 3200 rpm: 2400 rpm, the timer 800, in lian-li-linux's frame.
        d.set_fan(PUMP_CHANNEL, FanSet::Duty(75.0)).unwrap();
        let pump = sent(&fake, RF_AIO_PARAMS, mac);
        assert_eq!(pump.len(), 1, "at once");
        assert_eq!(pump[0], protocol::pump_frame(&mac, &MASTER, 1, 8, 1, 800).unwrap());
        // Its fans: the duty in their slots, the pump's slot held at 128.
        d.set_fan(FAN_CHANNEL, FanSet::Duty(50.0)).unwrap();
        assert_eq!(sent(&fake, RF_PWM, mac)[0][17..21], [127, 127, 127, 128]);
        assert_eq!(
            d.fan_readings(),
            [FanReading::new(FAN_CHANNEL, Some(1190), Some(50.0)), FanReading::new(PUMP_CHANNEL, Some(2400), Some(75.0))]
        );
        // Never below 1600 rpm: the LCD-S's timer 1590.
        d.set_fan(PUMP_CHANNEL, FanSet::Duty(10.0)).unwrap();
        let last = *sent(&fake, RF_AIO_PARAMS, mac).last().unwrap();
        assert_eq!(last[18 + 28..18 + 30], 1590u16.to_be_bytes());
        // The keepalive, with no lighting started.
        eventually("the pump's keepalive", || sent(&fake, RF_AIO_PARAMS, mac).len() >= 4);
        // The coolant, from the record's fourth fan type byte.
        let coolant = d.sensor_readings();
        assert_eq!(coolant.len(), 1);
        assert_eq!(
            (coolant[0].id.as_str(), coolant[0].kind, coolant[0].label.as_str(), coolant[0].value),
            ("lianli_wireless:313131313131/coolant", SensorKind::Temperature, "Coolant", 33.0)
        );
        // Its lighting: the pump head's ring, then the fans, in order.
        d.start().unwrap();
        let colors: Vec<Rgb> = (0..96).map(|i| Rgb::new(i as u8, 9, 8)).collect();
        d.write_frame(&colors).unwrap();
        eventually("the upload", || uploaded(&fake, mac).is_some());
        assert_eq!(uploaded(&fake, mac).unwrap(), protocol::frame_bytes(&colors, 96, false));
        assert!(only_candelas_commands(&fake));
        // The LCD-C without fans: the pump head alone, the pump from 64 %.
        let c = &devices[1];
        assert_eq!(c.info().name, "HydroShift II LCD-C Wireless (…32:32:32)");
        assert_eq!(zone_names(&**c), ["Pump Head"]);
        assert_eq!(c.fan_channels(), [FanChannel::pump(PUMP_CHANNEL, "Pump", 64.0).without_hand_back().rescued_by_one_set()]);
        assert!(c.capabilities().notes.iter().any(|n| n.contains("no Fans channel")));
        assert!(devices[1].sensor_readings().is_empty(), "no coolant reported");
    }

    #[test]
    fn strimers_cases_and_the_screen_ring_are_lit() {
        let macs: [Mac; 5] = [[0x41; 6], [0x42; 6], [0x43; 6], [0x44; 6], [0x45; 6]];
        let (mut devices, notes, fake) = open(vec![
            dev(macs[0], 1, 2, 0, [0; 4], [0; 4]),
            dev(macs[1], 2, 7, 0, [0; 4], [0; 4]),
            dev(macs[2], 3, 65, 0, [0; 4], [0; 4]),
            dev(macs[3], 4, 66, 3, [0; 4], [900, 910, 920, 0]),
            dev(macs[4], 5, 88, 0, [0; 4], [0; 4]),
        ]);
        assert_eq!(devices.len(), 4, "{notes:?}");
        // The Strimer whose LEDs lian-li-linux doesn't know: left alone, said so.
        assert!(
            notes.iter().any(|n| n.contains("42:42:42:42:42:42") && n.contains("device type 7")),
            "{notes:?}"
        );
        assert_eq!(notes.len(), 1, "{notes:?}");
        let expect = [
            ("Strimer Plus Wireless (…41:41:41)", DeviceKind::LedStrip, 132, false),
            ("LANCOOL 217 INF (…43:43:43)", DeviceKind::Fan, 96, true),
            ("Vector V150 INF (…44:44:44)", DeviceKind::Fan, 88, true),
            ("Universal Screen 8.8″ Wireless (…45:45:45)", DeviceKind::Other, 88, true),
        ];
        for (d, (name, kind, leds, untested)) in devices.iter_mut().zip(expect) {
            assert_eq!((d.info().name.as_str(), d.info().kind), (name, kind));
            assert_eq!(d.total_leds(), leds, "{name}");
            let caps = d.capabilities().notes;
            assert_eq!(caps.iter().any(|n| n.contains("Not yet tested")), untested, "{name}: {caps:?}");
            assert!(caps.iter().any(|n| n.contains("LED layout")), "{name}: {caps:?}");
            assert!(d.sensor_readings().is_empty());
        }
        assert_eq!(zone_names(&*devices[0]), (1..=6).map(|k| format!("Segment {k}")).collect::<Vec<_>>());
        assert_eq!(zone_names(&*devices[1]), ["Front", "Rear"]);
        assert_eq!(zone_names(&*devices[3]), ["Screen Ring"]);
        // Only the V150's fans have a speed here.
        for i in [0, 1, 3] {
            let d = &mut devices[i];
            assert!(d.fan_channels().is_empty() && d.fan_readings().is_empty(), "{}", d.info().name);
        }
        assert!(devices[1].capabilities().notes.iter().any(|n| n.contains("lighting only")));
        assert!(matches!(devices[1].set_fan(FAN_CHANNEL, FanSet::Duty(50.0)), Err(DeviceError::Unsupported(_))));
        let v150 = &mut devices[2];
        assert_eq!(
            v150.fan_channels(),
            [FanChannel::fan(FAN_CHANNEL, "Fans", 3).with_min_duty(10.0).without_hand_back().rescued_by_one_set().kept_steady()]
        );
        assert!(matches!(v150.set_fan(PUMP_CHANNEL, FanSet::Duty(50.0)), Err(DeviceError::Unsupported(_))));
        v150.set_fan(FAN_CHANNEL, FanSet::Duty(50.0)).unwrap();
        assert_eq!(sent(&fake, RF_PWM, macs[3])[0][17..21], [127, 127, 127, 0]);
        assert_eq!(v150.fan_readings(), [FanReading::new(FAN_CHANNEL, Some(900), Some(50.0))]);
        // The Strimer's frame goes out in order, line after line.
        let d = &mut devices[0];
        d.start().unwrap();
        let colors: Vec<Rgb> = (0..132).map(|i| Rgb::new(i as u8, 5, 6)).collect();
        d.write_frame(&colors).unwrap();
        eventually("the upload", || uploaded(&fake, macs[0]).is_some());
        assert_eq!(uploaded(&fake, macs[0]).unwrap(), protocol::frame_bytes(&colors, 132, false));
        assert!(only_candelas_commands(&fake));
        assert!(sent(&fake, RF_PWM, macs[0]).is_empty() && sent(&fake, RF_AIO_PARAMS, macs[0]).is_empty());
    }

    #[test]
    fn clusters_over_one_upload_are_left_alone() {
        // 85 LEDs a fan: three fans are exactly one upload, four too many.
        let set = with(vec![(
            component("test.big", "Big fan", 201, 40, 45),
            ComponentSource::User,
        )]);
        let (devices, notes, _fake) = open_with(
            &set,
            vec![
                rec([1; 6], MASTER, 8, 1, 3, 201),
                rec([2; 6], MASTER, 8, 2, 4, 201),
            ],
        );
        assert_eq!(devices.len(), 1, "{notes:?}");
        assert_eq!(devices[0].total_leds(), 255);
        assert!(
            notes.iter().any(|n| n.contains("02:02:02:02:02:02")
                && n.contains("test.big")
                && n.contains("340")
                && n.contains("255")),
            "{notes:?}"
        );
        // Nothing to drive at all: the note says why, no other.
        let (devices, notes, _fake) = open_with(&set, vec![rec([2; 6], MASTER, 8, 2, 4, 201)]);
        assert!(devices.is_empty());
        assert_eq!(notes.len(), 1, "{notes:?}");
    }

    #[test]
    fn the_first_fan_decides_and_mixed_types_are_named() {
        let mut mixed = rec([1; 6], MASTER, 8, 1, 3, 36);
        mixed[24..28].copy_from_slice(&[36, 50, 36, 0]);
        let (devices, notes, _fake) = open(vec![mixed]);
        assert_eq!(devices.len(), 1);
        assert_eq!(
            devices[0].info().product.as_deref(),
            Some(SL_INF_WIRELESS_120)
        );
        assert!(
            notes
                .iter()
                .any(|n| n.contains("01:01:01:01:01:01") && n.contains("36, 50, 36")),
            "{notes:?}"
        );
        // An odd address and no component: both said.
        let (devices, notes, _fake) = open(vec![rec([6; 6], MASTER, 8, 0x50, 1, 160)]);
        assert!(devices.is_empty());
        assert!(
            notes.iter().any(|n| n.contains("receiver slot 80")),
            "{notes:?}"
        );
        assert!(
            notes.iter().any(|n| n.contains("lianli_wireless:160")),
            "{notes:?}"
        );
    }

    #[test]
    fn notes_explain_what_is_not_driven() {
        // No SL-INF cluster bound here: nothing opened.
        let (devices, notes, _fake) = open(vec![rec([5; 6], [0xB0, 0, 0, 0, 0, 1], 8, 1, 3, 36)]);
        assert!(devices.is_empty());
        assert!(
            notes.iter().any(|n| n.contains("no wireless fans")),
            "{notes:?}"
        );
        // Bound but at an address L-Connect would correct: named, and a device of
        // its own, so its page says what goes on (the radio sends it back).
        let (devices, notes, _fake) = open(vec![
            rec([1; 6], MASTER, 8, 1, 3, 36),
            rec([6; 6], MASTER, 8, 0x50, 1, 36),
        ]);
        assert_eq!(devices.len(), 2);
        assert!(
            notes
                .iter()
                .any(|n| n.contains("06:06:06:06:06:06") && n.contains("receiver slot 80") && n.contains("Put it back")),
            "{notes:?}"
        );
        assert!(!devices[1].info().location.contains("slot"), "{}", devices[1].info().location);
        // A cooler too.
        let (devices, notes, _fake) = open(vec![dev([7; 6], 0x50, 10, 2, [0; 4], [0; 4])]);
        assert_eq!(devices.len(), 1);
        assert!(
            notes
                .iter()
                .any(|n| n.contains("HydroShift II LCD-C Wireless 07:07:07:07:07:07") && n.contains("slot 80")),
            "{notes:?}"
        );
        // A silent transmitter.
        let fake = Fake::new(MASTER, vec![rec([1; 6], MASTER, 8, 1, 3, 36)]);
        fake.state().master = None;
        let (devices, notes) = open_clusters(Box::new(fake), "usb 1-4", &REACH);
        assert!(
            devices.is_empty() && notes[0].contains("master query"),
            "{notes:?}"
        );
    }

    #[test]
    fn the_engines_cycle_plays_as_a_loop_and_the_status_says_so() {
        let (mut devices, _notes, fake) = open(vec![rec([1; 6], MASTER, 8, 1, 2, 36)]);
        let d = &mut devices[0];
        assert!(d.plays_cycles());
        d.start().unwrap();
        // Two fans, a colour going round once a second, 20 frames.
        let frames: Vec<Vec<Rgb>> = (0..20u8).map(|k| vec![Rgb::new(k * 12, 255 - k * 12, 40); 88]).collect();
        d.write_frame(&frames[0]).unwrap();
        let cycle = LightCycle { frames, period: Duration::from_secs(1), start: Instant::now(), exact: true, lap: None, unfaded: Vec::new(), shortest: Vec::new() };
        d.offer_cycle(Ok(cycle.clone())).unwrap();
        eventually("the loop", || matches!(d.playback(), Some(Playback::Loop { frames: 20, .. })));
        let counts: Vec<u16> = fake
            .frames()
            .iter()
            .filter(|f| f.2[1] == RF_SET_RGB && f.2[18] == 0)
            .map(|f| u16::from_be_bytes([f.2[25], f.2[26]]))
            .collect();
        assert!(counts.contains(&20), "{counts:?}");
        // A wrong size is refused politely: live, and why.
        let short = LightCycle { frames: vec![vec![Rgb::new(0, 0, 0); 44]; 4], ..cycle };
        d.offer_cycle(Ok(short)).unwrap();
        d.offer_cycle(Err("the effect reacts to sound".into())).unwrap();
        match d.playback() {
            Some(Playback::Live { max_fps, reason, .. }) => {
                assert_eq!(reason.as_deref(), Some("the effect reacts to sound"));
                assert!((max_fps - 5.0).abs() < 0.01, "{max_fps}");
            }
            other => panic!("{other:?}"),
        }
        assert!(no_speed_or_flash(&fake));
    }

    #[test]
    fn frames_speeds_and_the_clock_reach_the_radio() {
        let (mut devices, _notes, fake) = open(vec![rec([1; 6], MASTER, 8, 1, 2, 36)]);
        let d = &mut devices[0];
        fake.clear();
        d.start().unwrap();
        let colors: Vec<Rgb> = (0..88).map(|i| Rgb::new(i as u8, 10, 200)).collect();
        d.write_frame(&colors).unwrap();
        eventually("the upload", || {
            fake.frames().iter().any(|f| f.2[1] == RF_SET_RGB)
        });
        eventually("the clock", || {
            fake.frames().iter().any(|f| f.2[1] == RF_CLOCK)
        });
        // The uploaded bytes are the frame, RGB, fan 1 first.
        let frames = fake.frames();
        let header = frames
            .iter()
            .find(|f| f.2[1] == RF_SET_RGB && f.2[18] == 0)
            .unwrap()
            .2;
        let chunks = usize::from(header[19]);
        let len = u32::from_be_bytes(header[20..24].try_into().unwrap()) as usize;
        let mut data = Vec::new();
        for i in 1..chunks {
            let f = frames
                .iter()
                .rev()
                .find(|f| f.2[1] == RF_SET_RGB && usize::from(f.2[18]) == i)
                .unwrap()
                .2;
            data.extend_from_slice(&f[20..]);
        }
        data.truncate(len);
        let raw = tinyuz::decompress(&data, 1000).unwrap();
        assert_eq!(raw, protocol::frame_bytes(&colors, SL_INF_LEDS, false));
        assert_eq!(&raw[..3], &[0, 10, 200]);
        // An unchanged frame isn't handed on again.
        let before = fake.state().writes.len();
        d.write_frame(&colors).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        let rgb_after = fake.state().writes[before..]
            .iter()
            .filter(|(_, p)| p[0] == 0x10 && p[4..6] == [0x12, RF_SET_RGB])
            .count();
        assert_eq!(rgb_after, 0);
        assert!(d.write_frame(&colors[..10]).is_err(), "wrong length");
        // No speed until the service sets one; then L-Connect's floor.
        assert!(fake.frames().iter().all(|f| f.2[1] != RF_PWM));
        assert_eq!(
            d.fan_readings(),
            vec![FanReading::new("fans", Some(0x4B0), None)]
        );
        d.set_fan("fans", FanSet::Duty(5.0)).unwrap();
        let pwm = fake
            .frames()
            .into_iter()
            .find(|f| f.2[1] == RF_PWM)
            .unwrap()
            .2;
        assert_eq!(&pwm[16..21], &[1, 28, 28, 0, 0]);
        assert_eq!(d.fan_readings()[0].duty, Some(11.0));
        assert!(d.set_fan("port1", FanSet::Duty(50.0)).is_err());
        d.set_fan("fans", FanSet::Hardware).unwrap();
        assert_eq!(d.fan_readings()[0].duty, None);
        // Stopped: no more I/O at all once the radio is idle.
        d.stop().unwrap();
        std::thread::sleep(Duration::from_millis(50));
        fake.clear();
        std::thread::sleep(Duration::from_millis(1200));
        assert!(
            fake.state().writes.is_empty(),
            "idle while no lighting runs"
        );
        // Never a flash commit or a motherboard-sync command, from start to stop.
        assert!(
            fake.frames()
                .iter()
                .all(|f| ![protocol::RF_SAVE_CONFIG, protocol::RF_MB_LIGHT_SYNC].contains(&f.2[1]))
        );
    }

    #[test]
    fn a_moved_cluster_says_so_and_put_back_can_be_turned_off() {
        let (mut devices, _notes, fake) = open(vec![rec([1; 6], MASTER, 8, 1, 2, 36)]);
        let d = &mut devices[0];
        let option = d.options().into_iter().find(|o| o.key == OPT_PUT_BACK).unwrap();
        assert_eq!(option.label, "Put it back");
        assert!(d.set_option(OPT_PUT_BACK, &serde_json::json!(false)).is_ok());
        assert!(d.set_option(OPT_PUT_BACK, &serde_json::json!("yes")).is_err());
        assert!(d.set_option("channel", &serde_json::json!(3)).is_err());
        d.start().unwrap();
        assert_eq!(d.warning(), None);
        fake.state().records = vec![rec([1; 6], MASTER, 20, 20, 2, 36)];
        eventually("the warning", || {
            d.warning().is_some_and(|w| w.contains("channel 20") && w.contains("Turn on \"Put it back\""))
        });
        assert!(fake.frames().iter().all(|f| f.1 != 0xFF || f.2[1] != RF_PWM), "off: no rebind");
        d.set_option(OPT_PUT_BACK, &serde_json::json!(true)).unwrap();
        eventually("the rebind", || {
            fake.frames().iter().any(|f| f.1 == 0xFF && f.2[1] == RF_PWM && f.2[14..16] == [1, 8])
        });
        assert!(d.warning().unwrap().contains("sending it back to channel 8"));
        fake.state().records = vec![rec([1; 6], MASTER, 8, 1, 2, 36)];
        eventually("the warning gone", || d.warning().is_none());
        assert!(fake.frames().iter().all(|f| f.2[1] != protocol::RF_SAVE_CONFIG));
    }

    /// What the emergency service does with clusters it opened afresh (lighting never
    /// started): full speed (none can be handed back), then the release. Each duty
    /// goes out at once and three times more with the release, nothing but the
    /// radio's own upkeep goes with it, and the radio is idle afterwards.
    #[test]
    fn the_emergency_service_rescues_fans_and_pump_with_one_set() {
        let (fans, cooler) = ([1; 6], [0x31; 6]);
        let (mut devices, notes, fake) =
            open(vec![rec(fans, MASTER, 8, 1, 2, 36), dev(cooler, 2, 11, 2, [41, 41, 0, 30], [0; 4])]);
        assert_eq!(devices.len(), 2, "{notes:?}");
        fake.clear();
        for d in &mut devices {
            assert!(d.fan_channels().iter().all(|c| c.rescued_by == candela_core::RescueBy::OneSet));
            let sets: Vec<(String, FanSet)> =
                d.fan_channels().into_iter().map(|c| (c.id, FanSet::Duty(100.0))).collect();
            let done = d.rescue_fans(&sets);
            assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
        }
        // In order: the fans' duty, three times more with their release; the cooler's
        // fans the same, its pump's frame the same. Besides: only the clock broadcast,
        // which the radio sends while a speed is held.
        type Frames = Vec<(u8, Mac)>;
        let (to_them, upkeep): (Frames, Frames) = fake
            .frames()
            .iter()
            .map(|f| (f.2[1], f.2[2..8].try_into().unwrap()))
            .partition(|(_, mac)| [fans, cooler].contains(mac));
        assert!(upkeep.iter().all(|(cmd, _)| *cmd == RF_CLOCK), "{upkeep:?}");
        let order = to_them;
        let (pwm, pump) = (RF_PWM, RF_AIO_PARAMS);
        assert_eq!(
            order,
            [
                [(pwm, fans); 4].as_slice(),
                &[(pwm, cooler), (pump, cooler)],
                &[(pwm, cooler); 3],
                &[(pump, cooler); 3],
            ]
            .concat()
        );
        // Full speed in every fan slot (the cooler's pump slot at its 128), the pump's
        // timer at 0: 3200 rpm.
        let duties = |mac| -> Vec<Vec<u8>> { sent(&fake, RF_PWM, mac).iter().map(|f| f[16..21].to_vec()).collect() };
        assert_eq!(duties(fans), vec![vec![1, 255, 255, 0, 0]; 4]);
        assert_eq!(duties(cooler), vec![vec![2, 255, 255, 0, 128]; 4]);
        let full = protocol::pump_frame(&cooler, &MASTER, 2, 8, 2, 0).unwrap();
        assert_eq!(sent(&fake, RF_AIO_PARAMS, cooler), [full; 4]);
        std::thread::sleep(Duration::from_millis(50));
        fake.clear();
        std::thread::sleep(Duration::from_millis(1200));
        assert!(fake.state().writes.is_empty(), "idle once let go of");
    }

    #[test]
    fn a_held_speed_keeps_the_radio_going_until_it_is_released() {
        let (mut devices, _notes, fake) = open(vec![dev([0x31; 6], 1, 11, 2, [41, 41, 0, 30], [0; 4])]);
        let d = &mut devices[0];
        // Lighting never started: the pump's duty alone keeps the keepalive and the
        // clock going.
        d.set_fan(PUMP_CHANNEL, FanSet::Duty(80.0)).unwrap();
        eventually("the keepalive and the clock", || {
            sent(&fake, RF_AIO_PARAMS, [0x31; 6]).len() >= 2 && fake.frames().iter().any(|f| f.2[1] == RF_CLOCK)
        });
        // Released (the service's exit, or the device dropped): idle again.
        d.set_fan(PUMP_CHANNEL, FanSet::Release).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        fake.clear();
        std::thread::sleep(Duration::from_millis(1200));
        assert!(fake.state().writes.is_empty(), "idle once nothing is held");
    }

    #[test]
    fn a_lost_controller_fails_the_devices() {
        let (mut devices, _notes, fake) = open(vec![rec([1; 6], MASTER, 8, 1, 1, 36)]);
        let d = &mut devices[0];
        d.start().unwrap();
        fake.state().fail = Some(|| DeviceError::Disconnected);
        eventually("the failure", || {
            matches!(d.keepalive(), Err(DeviceError::Disconnected))
        });
        assert!(matches!(
            d.write_frame(&[Rgb::WHITE; 44]),
            Err(DeviceError::Disconnected)
        ));
        assert!(d.start().is_err());
    }

    /// A panic in the radio thread fails the devices (so their workers reopen
    /// them) instead of leaving them answering `Ok` with nothing refreshing the
    /// fans' speed.
    #[test]
    fn a_panic_in_the_radio_thread_fails_the_devices() {
        let (mut devices, _notes, fake) = open(vec![rec([1; 6], MASTER, 8, 1, 1, 36)]);
        let d = &mut devices[0];
        d.start().unwrap();
        fake.state().panic = true;
        d.write_frame(&[Rgb::WHITE; 44]).unwrap();
        eventually(
            "the failure",
            || matches!(d.keepalive(), Err(DeviceError::Io(e)) if e.contains("radio thread stopped")),
        );
        assert!(d.set_fan("fans", FanSet::Duty(60.0)).is_err());
        assert!(d.start().is_err());
        // Dropping it still ends cleanly.
        drop(devices);
        assert_eq!(Arc::strong_count(&fake.0), 1);
    }

    #[test]
    fn dropping_the_devices_stops_the_thread_and_frees_the_dongles() {
        let (devices, _notes, fake) = open(vec![
            rec([1; 6], MASTER, 8, 1, 1, 36),
            rec([2; 6], MASTER, 8, 2, 1, 36),
        ]);
        assert_eq!(
            Arc::strong_count(&fake.0),
            2,
            "the test's handle and the radio's"
        );
        drop(devices);
        assert_eq!(
            Arc::strong_count(&fake.0),
            1,
            "the radio (and its dongles) are gone"
        );
    }
}

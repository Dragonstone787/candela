//! Corsair iCUE COMMANDER CORE family: the COMMANDER CORE that comes with ELITE
//! CAPELLIX and ELITE LCD coolers (`1b1c:0c1c`), its 2022 revision, also called
//! COMMANDER ST (`0c32`), the COMMANDER CORE XT (`0c2a`), and the iCUE COMMANDER DUO
//! in its USB mode (`0c56`).
//!
//! Facts, sources and what is a guess are in the research note
//! `docs/research/corsair-commander-core.md`; the packets are in [`protocol`]. The
//! DUO's differences come from the written description
//! `docs/protocols/corsair-coolers-psu.md` alone (sections 2.5, 4.4, 7.4 and 11).
//! What it does with an LCD pump head (the ring, the cooler's name, its screen) comes
//! from the written description `docs/protocols/corsair-commander-core-lcd.md` alone
//! (sections 7, 9 and 10).
//!
//! # The COMMANDER DUO
//!
//! Two fan headers (a fan on one reads `03`, not `07` or `02`), two temperature
//! probes, no pump, and two ARGB ports of at most 50 LEDs. It counts each port's LEDs
//! itself, only when it powers up; Candela lights a port with exactly that count, port
//! 1's LEDs first in the colour stream, and can't light one it counted nothing on. Its
//! LED port setup (endpoints `1e` and `1d` and the apply step) is never written, as it
//! is unknown whether the controller keeps it ([`protocol::port_setup_command`],
//! refused for it on every report, as is a frame of more LEDs than it counted). That
//! the ports light without it is untested (open question 8 of the description).
//!
//! Candela holds the DUO only while fan control manages one of its fans or its owner
//! chose Candela's colours for the ports (an option, off at first), as its stored fan
//! curves can't run meanwhile ([`Core::hands_off`]): opening it reads what is
//! connected and hands it straight back, so until then it runs the fan settings and
//! lighting stored in it, and its speeds and probes aren't read (a read needs software
//! mode). Letting go of both hands it back again. The emergency service's rescue is
//! that hand-back ([`Core::rescue_fans`]): opening the DUO afresh hands it back to its
//! own mode, where it runs the fan settings stored in it, and a channel is done once
//! the DUO answered that with `00` (else the hand-back goes out again). Full speed
//! can't be held instead: a speed needs software mode, which dropping it ends.
//!
//! # What the controller reports
//!
//! It measures what is on each of its six RGB fan ports and on the AIO port: whether
//! a device is there and how many LEDs it has (4 an ML PRO fan, 8 an SP or ML ELITE,
//! 16 an LL, 34 a QL, 29 an ELITE CAPELLIX pump head…), and whether a fan is on each
//! fan header. It doesn't know a fan's model or size, so the layout Candela draws
//! and lights a port with is chosen by its LED count from the components that fit
//! `corsair_rgb` (Candela's own, or the user's), and the port's LED layout
//! offers the others with the same count (a QL120 or a QL140, an LL fan or an RGB
//! ELITE pump head). A count no layout has gets a plain ring of that many LEDs. The
//! CORE XT's 3-pin RGB port can't be seen at all: it is lit as iCUE set it up.
//!
//! # Looking (reads only)
//!
//! Opening it reads the mode, the firmware, whether a cooler is on the pump port
//! (property `65`), the pump head's version (`57`) and the radiator (`58`), takes
//! software mode, then reads the LED detection, the fan headers, the speeds, the
//! temperatures and the LED port types. A pump is attached when its header says so,
//! it turns faster than 200 rpm, property `65` reads 0, or its ring was measured.
//! An LCD pump head may not have its ring measured that early (the description's
//! section 8): the detection is then read again 0.5 s and 2 s after the switch, and
//! once more after a port types write. Every answer goes to the debug log, and one
//! line at info level says what was found.
//!
//! # The LED port types
//!
//! The colour stream is one buffer: channel 0 (the pump head, or the XT's 3-pin
//! port), then the six fan ports, each taking as many LEDs as the device type the
//! host set for it says. iCUE sets those types from what the controller detected
//! every time it starts; Candela reads them, and writes them the same way (followed
//! by the apply step) only when they don't match what is plugged in. While a pump is
//! attached, channel 0 keeps the pump type whether or not its ring was measured:
//! a table that takes it away is never sent (the link refuses it); with no pump it
//! is set to nothing, as iCUE does, and with the pump header still starting up it
//! is left as set. The XT's 3-pin port is never rewritten (Candela can't see what is
//! on it): it takes the LED count set for it, or what its device types add up to.
//! When neither says (a type Candela doesn't know and no count), nothing is lit,
//! since every port after it would get the wrong colours; a note says why.
//!
//! # A ring that wasn't measured
//!
//! The pump type's slots are the ring's measured count. Without one, Candela can't
//! know them: the user's choice (24, 29 or not lit, an option kept with the
//! device's settings, so per controller serial) is used, else the size the pump
//! version gives (24 for an ELITE LCD or LCD XT head, 29 for an ELITE CAPELLIX), else
//! 24 with an LCD module plugged in and 29 without. A wrong size shifts every fan's
//! colours, so the device says so, and the Devices page offers a colours-only check
//! (the ring red, each fan port a colour of its own). The detection is read when the
//! controller is opened (at start, on a rescan, when it is plugged in), not when it
//! is started again after a wake: section 7.7 is a guess (open question 14.3.5).
//!
//! # The cooler
//!
//! With a pump attached, the device is named after the cooler: the radiator gives
//! H100i, H115i, H150i or H170i, the pump version with whether an ELITE LCD module is
//! plugged in gives ELITE CAPELLIX, ELITE LCD, ELITE LCD XT or ELITE CAPELLIX XT. Its
//! fan ports start with the fans that come in that cooler's box (the radiator's fan
//! size; ML RGB ELITE fans with an ELITE LCD, AF RGB ELITE with an LCD XT) unless the
//! user has a layout of their own for the count. The LCD module is a
//! USB device of its own, driven by the screens' driver: the drawing has a screen
//! inside the ring, which the service pairs with one module (the only one, the one
//! on the same USB hub, or the user's pick).
//!
//! # Taking the controller
//!
//! Nothing can be read in its own (hardware) mode, so opening it switches to
//! software mode, and Candela keeps it from then on: its lighting, and every fan and
//! the pump. Starting opens the colour stream, sends a black frame and every speed;
//! frames then go out in pieces sized to the controller's reports when they change,
//! and at least every 3 seconds (on firmware 2.11 the LEDs reportedly go dark about
//! 10 s after the last frame). Speeds and temperatures are read once a second, as
//! iCUE does, which keeps the controller in software mode. When it answers a read
//! with an error, or not at all, it is taken again, at most every 2 s; the calls in
//! between say why the last try failed, and after [`GIVE_UP_AFTER`] tries in a row it
//! ends in [`DeviceError::NotAnswering`]: the service then hands it back (its stored
//! settings run, if it still hears), closes it and opens it again now and then. Stopping (and
//! dropping the device) closes the colour stream and hands it back: it then runs the
//! lighting and fan settings stored in it.
//!
//! # Fans and the pump
//!
//! In software mode the stored fan settings don't run, so every fan header and the
//! pump get a speed in every write, as iCUE does: the user's, for channels under
//! Candela's fan control, else a default ([`default_duty`]). Fans never go below
//! 20 % (iCUE's own minimum), the pump never below 60 % (at 0 % the pump reports a
//! failure until the PC is switched off; SignalRGB keeps 60 %).
//!
//! The protocol leaves no way to keep the stored settings running while Candela
//! reads or lights the controller: nothing can be read in hardware mode, and in
//! software mode the stored curves don't run and the fans follow whatever the
//! speed table holds, unknown after power-up (section 5.5 of the research note).
//! So a speed has to go out as soon as the controller is taken, before the user's
//! curves can be known. Until fan control first speaks to the device (its
//! duties, or hand-backs to the default), and for at most [`SETTLE`], the pump
//! runs at [`PUMP_START`] (full) rather than its default: the one channel whose
//! too low a speed does harm gets the safe end while nothing better is known.
//! The fans keep their coolant-following default meanwhile (full above 45 °C).
//! These start-up speeds first go out at the end of the opening, as soon as the
//! fan headers are known, not only when the device is started (third check, 14.4
//! item 3 of the LCD description), tried up to three times; the pump port gets them
//! also while it is unsure what is on it.
//!
//! The CORE XT and the DUO have no pump port: a custom loop's pump goes on a fan
//! header. The user can mark any of their headers as a pump's (an option per header,
//! as on the Commander Pro): it is then a pump channel, never below 60 % (the link
//! refuses less, as for the CORE's pump), with the pump's default.
//!
//! When Candela lets go of the controller (a stop, the device dropped, the
//! controller given up), it runs its hardware speed settings, set by iCUE or
//! liquidctl, never by Candela (section 11 of the LCD description), not the speeds
//! Candela set last. So every channel is only ever handed back: no speed for after
//! Candela can be chosen. The emergency service's rescue is that hand-back too
//! ([`Core::rescue_fans`]), not a timeout of the controller's: none is established;
//! a hand-back the controller doesn't take is followed by full speed on every
//! header. A stop counts the controller as handed back only once it answered, and
//! tries again while another program keeps the shared lock.
//!
//! # What is never sent
//!
//! Only [`protocol::allowed`] commands go out, checked on every report: nothing
//! that writes the stored lighting and fan profile (endpoint `07` and its files),
//! the hardware speed settings, the LED counts, the brightness, another property,
//! or the firmware, nor the LED port command `14`; while a pump is attached, no
//! port types that empty its channel; and no pump's speed below its floor.
//! Nothing is ever written only to find something out. On Windows every
//! exchange holds the lock FanControl, OpenRGB, SignalRGB and HWiNFO share for
//! Corsair controllers.

pub mod protocol;

#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::corsair_guard::Guard;
use crate::hid_util::{self, HidIo};
use candela_core::products::catalog;
use candela_core::products::chain::{Chain, ChainDevice, Naming, plain_strip};
use candela_core::products::component::{self, ComponentDef, ComponentKind, ComponentSet, FORMAT, LedGroup, Shape};
use candela_core::products::{corsair_rgb, parts};
use candela_core::products::svg::Path;
use candela_core::products::{DrawPath, Drawing, Model, PathRole, ProductModel, ScreenSpot};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult, FanChannel, FanReading,
    FanSet, OPTION_GROUP_LAYOUT, OutputMode, Rgb, SensorKind, SensorReading, ZoneInfo,
};
use candela_core::Resend;
use hidapi::HidApi;
use protocol::{Detected, Firmware, LED_CHANNELS, PUMP_TYPE, data_type, ep, prop};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "corsair_commander_core";

const VENDOR: &str = "Corsair";
const PID_CORE: u16 = 0x0C1C;
const PID_CORE_2022: u16 = 0x0C32;
const PID_CORE_XT: u16 = 0x0C2A;
const PID_DUO: u16 = 0x0C56;
/// The ELITE LCD module ("LCD cap"), a USB device of its own beside the controller.
const LCD_MODULES: [u16; 2] = [0x0C33, 0x0C39];
/// How the screens' driver names an LCD module: `corsair_lcd:1b1c:0c33:<serial>`.
const LCD_MODULE_ID: &str = "corsair_lcd:1b1c";

/// Devices handled by this driver, on their interface 0 (usage page `FF42`, usage
/// `01`). Other ids iCUE lists for the family (`0c1d`, `0c3c`–`0c3e`) were never seen
/// on a real unit; a device rule can open one as a COMMANDER CORE.
pub const SUPPORTED: &[SupportedDevice] = &[
    supported(PID_CORE, "iCUE COMMANDER CORE"),
    supported(PID_CORE_2022, "iCUE COMMANDER CORE (2022)"),
    supported(PID_CORE_XT, "iCUE COMMANDER CORE XT"),
    supported(PID_DUO, "iCUE COMMANDER DUO"),
];

const fn supported(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: 0x1B1C,
        pid: Some(pid),
        interface: Some(0),
        usage_page: Some(0xFF42),
        usage: Some(0x01),
        collection: None,
        experimental: true,
    }
}

/// What differs between the products.
#[derive(Debug)]
struct Product {
    pid: u16,
    /// An AIO port: channel 0 of the fan and LED tables is the pump.
    has_pump: bool,
    /// Candela always lights its RGB ports, and sets up their LED port types. Not the
    /// DUO's: see the module docs.
    lighting: bool,
    /// Fan headers in the speed tables, the pump first when there is one.
    headers: u8,
    /// Fan-header states (endpoint `1a`) that mean a fan is there.
    present: &'static [u8],
    /// The catalogue id its drawing shows.
    catalog: &'static str,
    /// Frames per second at most (the 2022 revision has 64-byte reports).
    max_fps: f32,
}

/// The fan-present states of the COMMANDER CORE and CORE XT.
const CORE_PRESENT: &[u8] = &[0x07, 0x02];

const PRODUCTS: &[Product] = &[
    Product {
        pid: PID_CORE,
        has_pump: true,
        lighting: true,
        headers: 7,
        present: CORE_PRESENT,
        catalog: catalog::COMMANDER_CORE,
        max_fps: 30.0,
    },
    Product {
        pid: PID_CORE_2022,
        has_pump: true,
        lighting: true,
        headers: 7,
        present: CORE_PRESENT,
        catalog: catalog::COMMANDER_CORE,
        max_fps: 20.0,
    },
    Product {
        pid: PID_CORE_XT,
        has_pump: false,
        lighting: true,
        headers: 6,
        present: CORE_PRESENT,
        catalog: catalog::COMMANDER_CORE_XT,
        max_fps: 30.0,
    },
    // Section 4.4 of the description: two headers, 03 for a fan (01 nothing), no
    // pump; its ports are lit by choice (see the module docs).
    Product {
        pid: PID_DUO,
        has_pump: false,
        lighting: false,
        headers: 2,
        present: &[0x03],
        catalog: catalog::COMMANDER_DUO,
        max_fps: 20.0,
    },
];

fn product_for(pid: u16) -> Option<&'static Product> {
    PRODUCTS.iter().find(|p| p.pid == pid)
}

impl Product {
    /// Output report length when the HID descriptor can't be read: what the products
    /// declared in every published log (the CORE on firmware 2, the only one sold
    /// for years; 1.x declared 1024).
    fn fallback_out_len(&self) -> usize {
        match self.pid {
            // The DUO: 64-byte reports (section 3 of the description).
            PID_CORE_2022 | PID_DUO => 64,
            PID_CORE_XT => 384,
            _ => 96,
        }
    }

    /// Fan headers in the speed tables, the pump first when there is one.
    fn speed_channels(&self) -> u8 {
        self.headers
    }

    /// Whether a fan header's state says a fan is on it.
    fn fan_present(&self, state: u8) -> bool {
        self.present.contains(&state)
    }

    /// The fan header of speed-table channel `ch` (from 1); 0 is the pump.
    fn header(&self, ch: u8) -> u8 {
        if self.has_pump { ch } else { ch + 1 }
    }
}

/// How long to wait for an answer.
const REPLY_TIMEOUT_MS: i32 = 500;
/// How long to wait for the answer to a piece of a colour frame.
const COLOUR_REPLY_TIMEOUT_MS: i32 = 100;
/// Notices (reports that aren't answers) and stale answers skipped while looking
/// for the right one.
const MAX_STALE: usize = 8;
/// Stale reports drained before each exchange.
const DRAIN_LIMIT: usize = 64;
/// Large enough for any input report of the family (768 bytes on old firmware).
const READ_BUF: usize = 1100;
/// How long to wait for the lock other Corsair programs share.
const LOCK_WAIT_MS: u32 = 1000;
/// Tries at the hand-back when Candela stops while another program keeps the shared
/// lock, [`Timing::retry`] apart, as the service tries a fan's exit setting: then the
/// stop fails, and dropping the device tries once more.
const BACK_TRIES: u32 = 3;
/// Tries at the start-up speeds at the end of the opening, [`Timing::retry`] apart:
/// Open Link Hub repeats a speed write while the answer isn't `00` (4.4 of the
/// coolers' description).
const SPEED_TRIES: u32 = 3;
/// Speeds and temperatures are read this often (iCUE too), which keeps the
/// controller in software mode.
const POLL: Duration = Duration::from_secs(1);
/// A frame is sent again after this long, changed or not.
const REFRESH: Duration = Duration::from_secs(3);
/// After this long without an answer, the controller's mode is no longer taken for
/// granted.
const FRESH: Duration = Duration::from_secs(4);
/// Readings older than this are not shown.
const STALE_READINGS: Duration = Duration::from_secs(5);
/// The earliest a controller that fell back is taken again.
const RETAKE_PAUSE: Duration = Duration::from_secs(2);
/// Takes in a row that may fail before the controller is reported as not answering:
/// about when the service would have closed it for its errors anyway, but this way
/// it is opened again for as long as it takes.
const GIVE_UP_AFTER: u32 = 4;
/// Fans never run below this (iCUE's fixed-speed minimum for these controllers).
const FAN_MIN_DUTY: f32 = 20.0;
/// The pump never runs below this: at 0 % it reports a failure until the PC is
/// switched off; SignalRGB keeps 60 %, FanControl and OpenLinkHub 50 %.
const PUMP_FLOOR: f32 = 60.0;
/// The pump's speed until fan control first speaks to the device (at most
/// [`SETTLE`]): full, as FanControl starts it; never the default of a curve that
/// isn't known yet.
const PUMP_START: f32 = 100.0;
/// How long after taking the controller the pump runs at [`PUMP_START`] at most
/// while fan control hasn't spoken (it ticks every second; a device with no
/// channel under fan control hears nothing at all).
const SETTLE: Duration = Duration::from_secs(10);
/// Temperatures outside this range are not believed.
const TEMP_RANGE: std::ops::RangeInclusive<f64> = 1.0..=100.0;
/// Speeds at or below this are noise, read as stopped (OpenLinkHub ignores them too).
const RPM_NOISE: u16 = 20;
/// A pump turning faster than this is attached (section 7.2 of the LCD description).
const PUMP_TURNING: u16 = 200;
/// A fan header's state right after power-up, before it knows what is on it.
const HEADER_STARTING: u8 = 0x04;
/// Fan header 0's states that say no pump is there: `00` no pump, `01` nothing.
const HEADER_NO_PUMP: [u8; 2] = [0x00, 0x01];
/// How the log lines about what a controller reported start.
const LOG: &str = "COMMANDER CORE detection";

/// Option key of a port's layout, followed by its channel.
const OPT_LAYOUT: &str = "layout_port";
/// Option key of the ring's size, when the controller didn't measure it.
const OPT_RING: &str = "pump_ring";
/// Option key of whether Candela lights the DUO's ports.
const OPT_MODE: &str = "mode";
const MODE_OWN: &str = "Own lighting";
const MODE_CANDELA: &str = "Candela colours";
/// Most LEDs of one of the DUO's ARGB ports (sections 2.5 and 4.4).
const DUO_PORT_LEDS: u16 = 50;
/// The ring sizes to choose from, and their LEDs (0: not lit).
const RING_CHOICES: [(&str, u16); 3] = [("24 LEDs", 24), ("29 LEDs", 29), ("Not lit", 0)];
/// Option key of what a fan header of the CORE XT or the DUO drives: `fan<n>` and
/// this (as the Commander Pro's, so the service keeps a pump mark with the PC).
const OPT_DRIVES: &str = "_drives";
const DRIVES_FAN: &str = "Fan";
const DRIVES_PUMP: &str = "Pump";

const MODE_HELP: &str = "Own lighting: the controller runs the lighting stored in it. Candela colours: Candela lights its ARGB ports; the fan settings stored in it can't run meanwhile, so fans without a curve in Candela run at 50 %.";
const LAYOUT_HELP: &str = "Which layout this port is lit and drawn with: the controller only says how many LEDs the device has, so a QL120 and a QL140 (or an LL fan and an RGB ELITE pump head) look alike to it. Near full speed, a fan's top speed hints at its size (a 120 mm ML or AF RGB ELITE about 2000–2100 rpm, a 140 mm one 1600–1700), but Candela never speeds a fan up to find out.";
const RING_HELP: &str = "The controller didn't measure the pump head's ring, so Candela can't tell its size: an ELITE LCD or LCD XT head has 24 LEDs, an ELITE CAPELLIX head 29. A wrong size moves every fan's colours; the ring check on the LED layout tab shows which size is right. Not lit sends the ring no colours, and its screen is then shown on its own.";
const REWROTE_NOTE: &str = "The controller's LED port types didn't match what is plugged in, so Candela set them from what the controller measured, the pump port to a pump head while a cooler is attached. Whether the controller keeps them is unknown; iCUE sets them again whenever it starts.";
const FANS_NOTE: &str = "While Candela lights the controller, it can't run the fan and pump settings stored in it: Candela sets every fan and the pump. Those you haven't put under Candela's fan control follow the coolant temperature when an AIO is connected (fans 50 % up to 35 °C, 100 % from 45 °C; the pump 75 %, 100 % from 50 °C), and otherwise run at 50 % (75 % on a header marked Pump). After Candela, the controller runs the speeds set in it (by iCUE) again, so there is no speed to choose for when Candela stops.";
const DRIVES_HELP: &str = "The controller can't tell a pump from a fan. While Candela sets the speeds, a pump gets at least 60 % (75 % without a curve in Candela) and a fan at least 20 %. Otherwise (after Candela, or a COMMANDER DUO Candela leaves alone) the speeds set in the controller run.";
const ICUE_NOTE: &str = "iCUE (and its Corsair service) must not run at the same time.";
const DUO_FANS_NOTE: &str = "Candela leaves the COMMANDER DUO alone until you put one of its fans under Candela's fan control or choose Candela's colours for its ARGB ports: until then it runs the fan settings and lighting stored in it, and its fan speeds and probe temperatures aren't read. Meanwhile the controller can't run what is stored in it: a fan without a curve in Candela runs at 50 %, and its stored lighting may not run either. Everything stored comes back when Candela lets go of both or stops.";
// What the ARGB ports show in software mode without colours is open question 31.
const DUO_LIGHTING_NOTE: &str = "The COMMANDER DUO counts the LEDs on its ARGB ports only when it powers up: after plugging in a strip, switch the PC's power off once, then look for devices again.";

/// What the user is told when it can't be taken [`GIVE_UP_AFTER`] times in a row.
fn not_answering(name: &str) -> String {
    format!(
        "The {name} stopped answering, or another program controls it. Close iCUE if it runs; else unplug its USB \
         cable or switch the PC fully off to reset it. Until then its fans run on the settings stored in it, if it \
         still works."
    )
}

/// Waits that real hardware needs and tests don't.
#[derive(Clone, Copy, Debug)]
struct Timing {
    /// After switching to software mode.
    settle: Duration,
    /// After the first, black frame.
    first_frame: Duration,
    /// Between tries at a read that failed just after the switch, at the start-up
    /// speeds ([`SPEED_TRIES`]) and at a hand-back the shared lock kept back
    /// ([`BACK_TRIES`]).
    retry: Duration,
    /// When a pump is attached but its ring wasn't measured: the LED detection is
    /// read again this long after the switch to software mode, at each.
    ring_reads: [Duration; 2],
    /// … and once more this long after a port types write.
    after_write: Duration,
}

impl Timing {
    const REAL: Timing = Timing {
        settle: Duration::from_millis(150),
        first_frame: Duration::from_millis(40),
        retry: Duration::from_millis(300),
        ring_reads: [Duration::from_millis(500), Duration::from_secs(2)],
        after_write: Duration::from_millis(500),
    };
}

/// What went wrong talking to the controller.
#[derive(Debug)]
enum CoreError {
    /// A read or an open answered with an error status: it isn't in software mode
    /// (it fell back, or another program switched it) or its handles were taken.
    Refused(u8),
    /// Another program kept the shared lock, or the controller is between two tries.
    Busy,
    /// An answer that made no sense.
    Garbled(String),
    Io(DeviceError),
}

type CoreResult<T> = Result<T, CoreError>;

impl From<DeviceError> for CoreError {
    fn from(e: DeviceError) -> Self {
        CoreError::Io(e)
    }
}

impl From<CoreError> for DeviceError {
    fn from(e: CoreError) -> Self {
        match e {
            CoreError::Refused(s) => DeviceError::Protocol(format!(
                "the controller refused a read (status {s:02x}): it left software mode or another program uses it; Candela takes it again"
            )),
            CoreError::Busy => DeviceError::Io("another program kept the lock Corsair programs share".into()),
            CoreError::Garbled(s) => DeviceError::Protocol(s),
            CoreError::Io(e) => e,
        }
    }
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CoreError::Refused(s) => write!(f, "the controller refused a command (status {s:02x})"),
            CoreError::Busy => write!(f, "another program kept the lock Corsair programs share"),
            CoreError::Garbled(s) => write!(f, "{s}"),
            CoreError::Io(e) => write!(f, "{e}"),
        }
    }
}

/// Exchanges with the controller: one command, one answer, each whole exchange under
/// the shared lock and after draining what is left of older ones.
struct Link<I> {
    io: I,
    guard: Guard,
    /// Payload bytes of an output report.
    out_len: usize,
    /// The LED port types may be set: else nothing of the setup goes out
    /// ([`protocol::port_setup_command`]).
    port_setup: bool,
    /// The most colour bytes a frame may have: on the DUO three for each LED it
    /// counted, and with none nothing of the colour stream goes out.
    colour_max: usize,
    /// A pump is attached: no port types that empty its channel go out
    /// ([`protocol::empties_pump_channel`]).
    pump: bool,
    /// The speed-table channels that drive a pump (the CORE's attached pump, a header
    /// of the XT or the DUO marked as a pump's): no speed below [`PUMP_FLOOR`] goes
    /// out for them ([`protocol::speed_sets`]).
    pumps: Vec<u8>,
}

impl<I: HidIo> Link<I> {
    /// Runs `f` holding the shared lock, after draining stale answers.
    fn transaction<T>(&mut self, f: impl FnOnce(&mut Self) -> CoreResult<T>) -> CoreResult<T> {
        let _held = self.guard.lock(LOCK_WAIT_MS).ok_or(CoreError::Busy)?;
        self.drain()?;
        f(self)
    }

    fn drain(&mut self) -> CoreResult<()> {
        let mut buf = vec![0u8; READ_BUF];
        for _ in 0..DRAIN_LIMIT {
            match self.io.read_timeout(&mut buf, 0) {
                Ok(_) => {}
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    /// Writes one command; one outside the whitelist, or longer than a report, is
    /// refused here, whatever asked for it.
    fn send(&mut self, payload: &[u8]) -> CoreResult<()> {
        let unlit = (!self.port_setup && protocol::port_setup_command(payload))
            || (self.colour_max == 0 && protocol::colour_command(payload))
            || protocol::announced_colours(payload).is_some_and(|n| n > self.colour_max);
        let pump_lost = self.pump && protocol::empties_pump_channel(payload);
        if !protocol::allowed(payload) || unlit || pump_lost || payload.len() > self.out_len {
            return Err(CoreError::Garbled(format!(
                "refused to send {:02x?}: not a command Candela uses",
                &payload[..payload.len().min(4)]
            )));
        }
        let pump_slow = protocol::speed_sets(payload)
            .is_some_and(|sets| sets.iter().any(|&(ch, p)| self.pumps.contains(&ch) && f32::from(p) < PUMP_FLOOR));
        if pump_slow {
            return Err(CoreError::Garbled(format!("refused to send a pump a speed below {PUMP_FLOOR} %")));
        }
        self.io.write(&protocol::report(payload, self.out_len))?;
        Ok(())
    }

    /// The next answer (skipping the controller's own notices), waiting at most
    /// `timeout_ms` for each report.
    fn next(&mut self, timeout_ms: i32) -> CoreResult<Vec<u8>> {
        let mut buf = vec![0u8; READ_BUF];
        for _ in 0..MAX_STALE {
            let n = self.io.read_timeout(&mut buf, timeout_ms)?;
            if protocol::reply(&buf[..n]).is_some() {
                return Ok(buf[..n].to_vec());
            }
        }
        Err(CoreError::Garbled("only notices, no answer".into()))
    }

    /// A command and its answer: the next one that echoes the command (older
    /// answers are stale).
    fn exchange(&mut self, payload: &[u8]) -> CoreResult<Vec<u8>> {
        self.send(payload)?;
        for _ in 0..MAX_STALE {
            let r = self.next(REPLY_TIMEOUT_MS)?;
            if protocol::reply(&r).is_some_and(|x| x.echo == payload[1]) {
                return Ok(r);
            }
        }
        Err(CoreError::Garbled(format!("no answer to command {:02x}", payload[1])))
    }

    /// A command whose answer must say OK.
    fn checked(&mut self, payload: &[u8]) -> CoreResult<()> {
        let r = self.exchange(payload)?;
        match protocol::reply(&r).map(|x| x.status) {
            Some(protocol::OK) => Ok(()),
            Some(s) => Err(CoreError::Refused(s)),
            None => Err(CoreError::Garbled("no answer".into())),
        }
    }

    /// Reads property `p`.
    fn property(&mut self, p: u8) -> CoreResult<[u8; 4]> {
        let r = self.exchange(&protocol::get(p))?;
        let x = protocol::reply(&r).ok_or_else(|| CoreError::Garbled("no answer".into()))?;
        if x.status != protocol::OK {
            return Err(CoreError::Refused(x.status));
        }
        protocol::property(&x).ok_or_else(|| CoreError::Garbled(format!("property {p:02x} cut short")))
    }

    /// Switches to software or hardware mode. The answer's status isn't checked: the
    /// switch is what counts, and the next read tells.
    fn mode(&mut self, command: &[u8; 5]) -> CoreResult<()> {
        self.exchange(command).map(drop)
    }

    /// Back to hardware mode, the colour stream closed first if it is open. A close
    /// that fails doesn't keep the controller from its own mode, which ends the
    /// stream too. Gives the answer's status, unchecked as [`Self::mode`]'s (the
    /// emergency service's rescue looks at it).
    fn hardware_mode(&mut self, colours_open: bool) -> CoreResult<u8> {
        if colours_open && let Err(e) = self.exchange(&protocol::close(protocol::COLOURS_HANDLE)) {
            tracing::debug!("{LOG}: closing the colour stream: {e}");
        }
        let r = self.exchange(&protocol::HARDWARE_MODE)?;
        protocol::reply(&r).map(|x| x.status).ok_or_else(|| CoreError::Garbled("no answer".into()))
    }

    fn firmware(&mut self) -> CoreResult<Firmware> {
        self.property(protocol::prop::FIRMWARE).map(protocol::parse_firmware)
    }

    /// Reads `endpoint` on the data handle: close (in case something left it open),
    /// open, read, close. Returns the data after the data type.
    fn read_endpoint(&mut self, endpoint: u8, data_type: [u8; 2]) -> CoreResult<Vec<u8>> {
        self.exchange(&protocol::close(protocol::DATA_HANDLE))?;
        self.checked(&protocol::open(endpoint))?;
        let read = self.exchange(&protocol::READ).and_then(|r| {
            let x = protocol::reply(&r).ok_or_else(|| CoreError::Garbled("no answer".into()))?;
            if x.status != protocol::OK {
                return Err(CoreError::Refused(x.status));
            }
            protocol::read_data(&x, data_type)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| CoreError::Garbled(format!("endpoint {endpoint:02x} answered with other data")))
        });
        let closed = self.exchange(&protocol::close(protocol::DATA_HANDLE));
        let data = read?;
        closed?;
        Ok(data)
    }

    /// Writes `command` (one report) to `endpoint` on the data handle.
    fn write_endpoint(&mut self, endpoint: u8, command: &[u8]) -> CoreResult<()> {
        self.exchange(&protocol::close(protocol::DATA_HANDLE))?;
        self.checked(&protocol::open(endpoint))?;
        let written = self.checked(command);
        let closed = self.exchange(&protocol::close(protocol::DATA_HANDLE));
        written?;
        closed.map(drop)
    }

    /// Opens the colour stream (closing its handle first, in case it was left open).
    fn open_colours(&mut self) -> CoreResult<()> {
        self.exchange(&protocol::close(protocol::COLOURS_HANDLE))?;
        self.checked(&protocol::OPEN_COLOURS)
    }

    /// One frame: every piece, each answered; a missing answer is forgiven.
    fn write_colours(&mut self, rgb: &[u8]) -> CoreResult<()> {
        for command in protocol::colour_commands(rgb, self.out_len) {
            self.send(&command)?;
            match self.next(COLOUR_REPLY_TIMEOUT_MS) {
                Ok(_) | Err(CoreError::Io(DeviceError::Timeout)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

/// Whether a cooler is on the pump port, as far as the controller said (section 7.2,
/// step 4 of `docs/protocols/corsair-commander-core-lcd.md`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Pump {
    /// The product has no pump port (the XT, the DUO).
    #[default]
    NoPort,
    /// Its header reads `07` or `02`, it turns faster than 200 rpm, property `65`
    /// reads 0, or its ring was measured.
    Attached,
    /// None of that, and header 0 says there is no pump (`00`) or nothing (`01`).
    Absent,
    /// None of that, but header 0 is still starting up (`04`) or reads something
    /// else: channel 0's port type is left as it is set.
    Unsure,
}

/// What the controller said when it was opened.
#[derive(Clone, Debug, Default)]
struct Found {
    /// Per LED channel: what it measured (in any of the reads, the first count).
    detected: Vec<Detected>,
    /// Per fan header (the pump first on a CORE): its state.
    fans: Vec<u8>,
    /// Per fan header: the speed while it was looked at, in rpm.
    rpm: Vec<u16>,
    /// Per sensor, the temperature while it was looked at (the coolant first on a
    /// CORE): the start-up speeds follow it.
    temps: Vec<Option<f64>>,
    /// Per LED channel: the device types set for it, after Candela's check.
    types: Vec<Vec<u8>>,
    /// The LED counts set per channel (the XT's 3-pin port).
    counts: Vec<u16>,
    /// The AIO's radiator size in millimetres.
    radiator: Option<u16>,
    /// The pump head's version (property `57`), when the controller knows it.
    pump_version: Option<u32>,
    /// Property `65`: 0 a cooler is on the pump port, 3 nothing.
    pump_port: Option<u32>,
    pump: Pump,
    /// An ELITE LCD module was plugged in (the USB listing, not the controller).
    lcd_module: bool,
    /// The LED port types were rewritten to match what is plugged in.
    rewrote: bool,
}

impl Found {
    /// The controller measured the pump head's ring (or the XT's 3-pin port).
    fn ring_measured(&self) -> bool {
        matches!(self.detected.first(), Some(Detected::Leds(_)))
    }
}

/// Whether a cooler is on the pump port, from what was read.
fn pump_state(product: &Product, found: &Found) -> Pump {
    if !product.has_pump {
        return Pump::NoPort;
    }
    let header = found.fans.first().copied();
    let attached = header.is_some_and(|s| product.fan_present(s))
        || found.rpm.first().is_some_and(|&r| r > PUMP_TURNING)
        || found.pump_port == Some(0)
        || found.ring_measured();
    match header {
        _ if attached => Pump::Attached,
        Some(s) if HEADER_NO_PUMP.contains(&s) => Pump::Absent,
        _ => Pump::Unsure,
    }
}

/// The LED port types for what the controller detected (see the module docs).
fn wanted_types(pump: Pump, detected: &[Detected], current: &[Vec<u8>]) -> Vec<Vec<u8>> {
    (0..LED_CHANNELS)
        .map(|ch| {
            let found = detected.get(ch).copied().unwrap_or(Detected::Nothing);
            if ch == 0 {
                return match pump {
                    // Whether or not the ring was measured: never empty while a pump
                    // is attached (section 7.3 of the LCD description).
                    Pump::Attached => vec![PUMP_TYPE],
                    Pump::Absent => Vec::new(),
                    // The pump header still starting up, or the XT's 3-pin port
                    // (Candela can't see what is on it): as set.
                    Pump::Unsure | Pump::NoPort => current.first().cloned().unwrap_or_default(),
                };
            }
            match found {
                Detected::Leds(n) => protocol::type_for(n).map(|t| vec![t]).unwrap_or_default(),
                Detected::Nothing => Vec::new(),
            }
        })
        .collect()
}

/// How many LEDs the pump head's ring takes in the colour stream, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ring {
    /// The controller measured it.
    Measured(u16),
    /// Not measured: the user's choice (0 for not lit).
    Chosen(u16),
    /// Not measured, and nothing chosen: by the pump version, or by whether an LCD
    /// module is plugged in ([`default_ring`]).
    Default(u16),
}

impl Ring {
    fn leds(self) -> u16 {
        match self {
            Ring::Measured(n) | Ring::Chosen(n) | Ring::Default(n) => n,
        }
    }
}

/// The ring's size when it wasn't measured and the user chose none (section 7.4):
/// 24 for pump versions 3, 5 and 6 (ELITE LCD and LCD XT heads), 29 for 1 and 2
/// (ELITE CAPELLIX, with or without the LCD upgrade kit); for another version (none
/// is described: open question 14.3.4), 24 with an LCD module plugged in and 29
/// without.
fn default_ring(version: Option<u32>, lcd_module: bool) -> u16 {
    match version {
        Some(3 | 5 | 6) => 24,
        Some(1 | 2) => 29,
        _ if lcd_module => 24,
        _ => 29,
    }
}

/// The pump head's ring, when channel 0 is set up as a pump head.
fn ring_of(product: &Product, found: &Found, chosen: Option<u16>) -> Option<Ring> {
    if !product.has_pump || found.types.first().map(Vec::as_slice) != Some(&[PUMP_TYPE][..]) {
        return None;
    }
    Some(match found.detected.first() {
        Some(Detected::Leds(n)) => Ring::Measured(*n),
        _ => chosen.map_or_else(|| Ring::Default(default_ring(found.pump_version, found.lcd_module)), Ring::Chosen),
    })
}

/// The LED count of a ring size's choice.
fn ring_leds(choice: &str) -> Option<u16> {
    RING_CHOICES.iter().find(|(name, _)| *name == choice).map(|&(_, n)| n)
}

/// The choice that is a ring size.
fn ring_choice(leds: u16) -> &'static str {
    RING_CHOICES.iter().find(|&&(_, n)| n == leds).map_or(RING_CHOICES[0].0, |&(name, _)| name)
}

/// What the device says about a ring that wasn't measured.
fn ring_note(name: &str, ring: Ring, version: Option<u32>, lcd_module: bool) -> Option<String> {
    let why = match ring {
        Ring::Measured(_) => return None,
        Ring::Chosen(0) => {
            return Some(format!(
                "{name}: the controller didn't measure the pump head's ring, and you chose to leave it unlit: Candela sends it no colours. If the fans show colours meant for other ports, check the ring's size on the LED layout tab."
            ));
        }
        Ring::Chosen(_) => "as you chose".to_string(),
        Ring::Default(_) => match version {
            Some(v @ (1 | 2 | 3 | 5 | 6)) => format!("the count for pump version {v}"),
            _ if lcd_module => "as an LCD module is plugged in (an ELITE LCD head has 24)".to_string(),
            _ => "as no LCD module is plugged in (an ELITE CAPELLIX head has 29)".to_string(),
        },
    };
    Some(format!(
        "{name}: the controller didn't measure the pump head's ring, so Candela lights it as {} LEDs, {why}. If the ring or the fans show colours meant for another part, check the ring's size on the LED layout tab and choose it there.",
        ring.leds()
    ))
}

/// LEDs each channel takes in the colour stream with `types` set; `None` for a
/// channel nobody can tell (a device type Candela doesn't know, without a count).
fn stream_slots(product: &Product, found: &Found, ring: Option<Ring>) -> Vec<Option<u16>> {
    (0..LED_CHANNELS)
        .map(|ch| {
            let types = found.types.get(ch).map(Vec::as_slice).unwrap_or_default();
            match types {
                [] => Some(0),
                [PUMP_TYPE] if ch == 0 && product.has_pump => Some(ring.map_or(0, Ring::leds)),
                [PUMP_TYPE] => Some(match found.detected.get(ch) {
                    Some(Detected::Leds(n)) => *n,
                    _ => 0,
                }),
                _ if ch == 0 && !product.has_pump && found.counts.first().is_some_and(|&n| n > 0) => Some(found.counts[0]),
                _ => types.iter().map(|&t| protocol::type_leds(t)).sum(),
            }
        })
        .collect()
}

/// The AIO's model name from its radiator size (section 10 of the LCD description).
fn aio_model(radiator: Option<u16>) -> Option<&'static str> {
    match radiator? {
        240 => Some("H100i"),
        280 => Some("H115i"),
        360 => Some("H150i"),
        420 => Some("H170i"),
        _ => None,
    }
}

/// The cooler's line from its pump version and whether an LCD module is plugged in
/// (section 10 of the LCD description). A version 1 or 2 head with a module is taken
/// for a CAPELLIX with the upgrade kit (7.4; open question 14.3.3); other versions
/// aren't described, so the name leaves the line out (14.3.4).
fn cooler_line(version: Option<u32>, lcd_module: bool) -> Option<&'static str> {
    Some(match (version?, lcd_module) {
        (1 | 2, false) | (3, false) => "ELITE CAPELLIX",
        (1 | 2, true) => "ELITE CAPELLIX (LCD upgrade kit)",
        (3, true) => "ELITE LCD",
        (5 | 6, true) => "ELITE LCD XT",
        (5 | 6, false) => "ELITE CAPELLIX XT",
        _ => return None,
    })
}

/// The cooler's name, `"iCUE H150i ELITE LCD"`, from what the radiator and the pump
/// version say; `None` when neither says anything.
fn cooler_name(radiator: Option<u16>, version: Option<u32>, lcd_module: bool) -> Option<String> {
    let parts: Vec<&str> = [aio_model(radiator), cooler_line(version, lcd_module)].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| format!("iCUE {}", parts.join(" ")))
}

/// The fans that come in a cooler's box (section 10 of the LCD description): their
/// size from the radiator, and the family for the two lines the description names
/// (open question 14.3.2 for the others).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct BoxedFans {
    /// 120 or 140 mm.
    size: Option<u16>,
    /// The part of Candela's layout ids that names the family (`"ml_elite"`).
    family: Option<&'static str>,
}

impl BoxedFans {
    fn of(radiator: Option<u16>, version: Option<u32>, lcd_module: bool) -> Self {
        let size = match radiator {
            Some(280 | 420) => Some(140),
            Some(240 | 360) => Some(120),
            _ => None,
        };
        let family = match cooler_line(version, lcd_module) {
            Some("ELITE LCD") => Some("ml_elite"),
            Some("ELITE LCD XT") => Some("af_elite"),
            _ => None,
        };
        Self { size, family }
    }

    /// The layout a fan port starts with: of Candela's own layouts with the port's
    /// LED count, the box's family in the box's size (8 LEDs), else the box's size.
    /// `None` keeps the order: when the best layout is the user's, or nothing about
    /// the box is known.
    fn pick<'a>(&self, candidates: &'a [Arc<ComponentDef>]) -> Option<&'a Arc<ComponentDef>> {
        let first = candidates.first()?;
        if !first.id.starts_with(corsair_rgb::ID_PREFIX) || first.kind != ComponentKind::Fan {
            return None;
        }
        let own = |id: String| candidates.iter().find(|c| c.id == format!("{}{id}", corsair_rgb::ID_PREFIX));
        if let Some(family) = self.family
            && let Some(c) = own(format!("{family}{}", self.size.unwrap_or(120)))
        {
            return Some(c);
        }
        let size = self.size?.to_string();
        candidates
            .iter()
            .filter(|c| c.kind == ComponentKind::Fan && c.id.starts_with(corsair_rgb::ID_PREFIX))
            .find(|c| c.id.ends_with(&size))
    }
}

/// A layout for a device whose LED count no component has: a plain ring of that
/// many LEDs, as a 120 mm fan or a pump head.
fn generic_layout(leds: u16, pump: bool) -> Arc<ComponentDef> {
    let (kind, size, radius, name) = if pump {
        (ComponentKind::Round, 64.0, 26.0, format!("Pump head ({leds} LEDs)"))
    } else {
        (ComponentKind::Fan, 120.0, 50.0, format!("RGB device ({leds} LEDs)"))
    };
    Arc::new(ComponentDef {
        format: FORMAT.to_string(),
        id: format!("generic.corsair_rgb_{}{leds}", if pump { "pump_" } else { "" }),
        name,
        vendor: VENDOR.to_string(),
        kind,
        size_mm: [size, size],
        groups: vec![LedGroup {
            name: "LED".into(),
            shape: Shape::Ring {
                count: leds,
                center: [size / 2.0, size / 2.0],
                radius,
                start_deg: 0.0,
                clockwise: true,
            },
            reverse: false,
            led_mm: 4.0,
        }],
        fits: Vec::new(),
        description: String::new(),
        author: String::new(),
        version: 1,
        mount: pump.then(|| "cpu".to_string()),
        copies: Vec::new(),
        upright: false,
    })
}

/// The name a layout goes by in the layout choice; layouts with the same name are
/// told apart by their ids.
fn choice_name(c: &ComponentDef, all: &[Arc<ComponentDef>]) -> String {
    if all.iter().filter(|o| o.name == c.name).count() > 1 {
        format!("{} ({})", c.name, c.id)
    } else {
        c.name.clone()
    }
}

/// The layout saved as `name`: its [`choice_name`], or its plain name, as another
/// layout may have got the same one since.
fn chosen_layout<'a>(name: &str, all: &'a [Arc<ComponentDef>]) -> Option<&'a Arc<ComponentDef>> {
    all.iter().find(|c| choice_name(c, all) == name).or_else(|| all.iter().find(|c| c.name == name))
}

/// What the user chose for the ports.
#[derive(Clone, Debug, Default)]
struct Choices {
    /// Per LED channel, the layout's [`choice_name`].
    layouts: BTreeMap<u8, String>,
    /// The ring's LEDs when it isn't measured (0: not lit).
    ring: Option<u16>,
}

/// One lit LED channel.
#[derive(Clone, Debug)]
struct Port {
    /// 0 the pump head or the XT's 3-pin port, 1–6 the RGB fan ports.
    channel: u8,
    /// The layouts with as many LEDs as it takes in the colour stream, best first.
    choices: Vec<Arc<ComponentDef>>,
    /// What it is lit and drawn with.
    layout: Arc<ComponentDef>,
}

/// The lit channels and how they are drawn.
#[derive(Clone, Debug)]
struct Plan {
    ports: Vec<Port>,
    model: Model,
    notes: Vec<String>,
    /// The pump head's ring, when channel 0 is set up as one.
    ring: Option<Ring>,
}

/// How much of the pump head's drawing the LCD module's round screen takes, across.
const SCREEN_SHARE: f32 = 0.72;

/// Puts an LCD module's round screen inside the pump head's ring, which zone 0
/// draws at `rect` (section 7.6 of the LCD description). Which module it shows is
/// the service's to find out: the drawing names the ids a module may have.
fn add_screen(drawing: &mut Drawing, rect: [f32; 4]) {
    let side = rect[2].min(rect[3]) * SCREEN_SHARE;
    let (x, y) = (rect[0] + (rect[2] - side) / 2.0, rect[1] + (rect[3] - side) / 2.0);
    let r = side / 2.0;
    drawing.paths.push(DrawPath {
        role: PathRole::Screen,
        d: Path::new().circle(x + r, y + r, r).build(),
        lod: 1,
        zone: None,
    });
    drawing.screen = Some(ScreenSpot {
        lcd: None,
        rect_mm: [x, y, side, side],
        lcd_match: None,
        pairs_with: LCD_MODULES.iter().map(|pid| format!("{LCD_MODULE_ID}:{pid:04x}:")).collect(),
    });
}

/// The DUO's ports: each lit with the count the controller gave it, as a plain strip
/// unless a layout with as many LEDs is chosen.
fn make_duo_plan(product: &Product, found: &Found, set: &ComponentSet, choices: &Choices, name: &str) -> Plan {
    let mut ports = Vec::new();
    let mut notes = Vec::new();
    for (channel, detected) in (1u8..).zip(&found.detected).take(usize::from(product.headers)) {
        let Detected::Leds(n) = *detected else { continue };
        if n > DUO_PORT_LEDS {
            // What a longer port takes in the colour stream isn't described, so the
            // place of a port after it isn't known either.
            notes.push(format!(
                "{name}: ARGB port {channel} has {n} LEDs, more than the {DUO_PORT_LEDS} a port may have; it and any port after it stay dark."
            ));
            break;
        }
        let mut candidates = vec![plain_strip("corsair.commander_duo.argb_port", "Strip", n)];
        candidates.extend(set.all_for_argb(Some(usize::from(n))));
        // A pump head isn't offered on a plain port, but one chosen before stays.
        let chosen = choices.layouts.get(&channel);
        candidates.extend(set.all_for_corsair_rgb(Some(usize::from(n))).into_iter().filter(|c| {
            corsair_rgb::only_on_a_commander_core(&c.id) && chosen == Some(&c.name)
        }));
        let layout = chosen.and_then(|name| chosen_layout(name, &candidates)).unwrap_or(&candidates[0]).clone();
        ports.push(Port { channel, choices: candidates, layout });
    }
    let devices = ports
        .iter()
        .map(|p| {
            ChainDevice::new(p.layout.name.clone(), usize::from(p.channel), None, Arc::clone(&p.layout))
                .labelled(format!("ARGB port {}", p.channel))
        })
        .collect();
    let model = Chain::new(product.catalog, Naming::Ports, devices).model();
    Plan { ports, model, notes, ring: None }
}

/// Works out what is lit and how (see the module docs).
fn make_plan(product: &Product, found: &Found, set: &ComponentSet, choices: &Choices, name: &str) -> Plan {
    if !product.lighting {
        return make_duo_plan(product, found, set, choices, name);
    }
    let ring = ring_of(product, found, choices.ring);
    let slots = stream_slots(product, found, ring);
    let boxed = (found.pump == Pump::Attached).then(|| BoxedFans::of(found.radiator, found.pump_version, found.lcd_module));
    let mut ports = Vec::new();
    let mut notes = Vec::new();
    for ch in 0..LED_CHANNELS {
        let Some(n) = slots.get(ch).copied().flatten() else {
            notes.push(format!(
                "{name}: the RGB port is set up with a device type Candela doesn't know, so nothing on the controller is lit (every fan after it would get the wrong colours). Set the RGB port up in iCUE as a strip with its LED count, or as nothing."
            ));
            break;
        };
        let detected = found.detected.get(ch).copied().unwrap_or(Detected::Nothing);
        if n == 0 {
            match detected {
                Detected::Leds(d) if ch > 0 => notes.push(format!(
                    "{name}: the device on RGB port {ch} has {d} LEDs, which no Corsair fan type has; it stays dark."
                )),
                Detected::Leds(d) if !product.has_pump => notes.push(format!(
                    "{name}: {d} LEDs on the RGB port (a 5000T case's lighting?) aren't set up; set them up once in iCUE to light them."
                )),
                _ => {}
            }
            continue;
        }
        let pump = ch == 0 && product.has_pump;
        let channel = u8::try_from(ch).unwrap_or(0);
        if ch == 0 && !product.has_pump {
            // The 3-pin port: whatever iCUE set up there, as one run.
            let def = plain_strip("corsair.commander_core.rgb_port", "RGB port", n);
            ports.push(Port { channel, choices: Vec::new(), layout: def });
            continue;
        }
        let wanted = if pump { ComponentKind::Round } else { ComponentKind::Fan };
        // Corsair's own for that LED count first (the first is the default, as
        // before), then every other plain ARGB part with as many LEDs: the port
        // has a type code for its count, whoever made the fan.
        let mut candidates = set.all_for_corsair_rgb(Some(usize::from(n)));
        for other in set.all_for_argb(Some(usize::from(n))) {
            if !candidates.iter().any(|c| c.id == other.id) {
                candidates.push(other);
            }
        }
        // The kind the port is for first, keeping the order otherwise; the other
        // makers' parts, which came later, after all of those.
        let later = |c: &ComponentDef| parts::is_added(set, c);
        candidates.sort_by_key(|c| (later(c), c.kind != wanted));
        if candidates.first().is_some_and(|c| later(c)) {
            // Only theirs have this count: the port starts as the plain ring it
            // always was, and they can be chosen.
            candidates.insert(0, generic_layout(n, pump));
        }
        let layout = choices
            .layouts
            .get(&channel)
            .and_then(|name| chosen_layout(name, &candidates))
            .or_else(|| boxed.filter(|_| !pump).and_then(|b| b.pick(&candidates)))
            .or_else(|| candidates.first())
            .cloned()
            .unwrap_or_else(|| generic_layout(n, pump));
        ports.push(Port { channel, choices: candidates, layout });
    }
    let model_name = aio_model(found.radiator);
    let devices = ports
        .iter()
        .map(|p| {
            let mut name = p.layout.name.clone();
            if p.channel == 0
                && product.has_pump
                && let Some(m) = model_name
            {
                name = format!("{m} {name}");
            }
            let d = ChainDevice::new(name, usize::from(p.channel), None, Arc::clone(&p.layout));
            if p.channel == 0 && !product.has_pump { d.labelled("RGB port") } else { d }
        })
        .collect();
    let mut model = Chain::new(product.catalog, Naming::Ports, devices).model();
    // The pump head's screen, when an LCD module is plugged in and the ring is drawn.
    if found.lcd_module
        && found.pump == Pump::Attached
        && ports.first().is_some_and(|p| p.channel == 0)
        && let Some(rect) = model.drawing.zones.first().map(|z| z.rect_mm)
    {
        add_screen(&mut model.drawing, rect);
    }
    if found.fans.contains(&HEADER_STARTING) {
        notes.push(format!(
            "{name}: some fan headers were still starting up; look for devices again in a few seconds to find their fans."
        ));
    }
    Plan { ports, model, notes, ring }
}

/// What a fan or the pump the user hasn't put under Candela's control runs at while
/// Candela holds the controller, from the coolant temperature (CORE): fans 50 % up
/// to 35 °C and 100 % from 45 °C, the pump 75 % (iCUE's Quiet) up to 45 °C and 100 %
/// from 50 °C; without a reading fans run at 50 % and the pump at 75 %.
fn default_duty(pump: bool, coolant: Option<f64>) -> f32 {
    let ramp = |t: f64, (t0, d0): (f64, f64), (t1, d1): (f64, f64)| {
        if t <= t0 {
            d0
        } else if t >= t1 {
            d1
        } else {
            d0 + (d1 - d0) * (t - t0) / (t1 - t0)
        }
    };
    let duty = if pump {
        coolant.map_or(75.0, |t| ramp(t, (45.0, 75.0), (50.0, 100.0)))
    } else {
        coolant.map_or(50.0, |t| ramp(t, (35.0, 50.0), (45.0, 100.0)))
    };
    duty as f32
}

/// A COMMANDER CORE under Candela's control.
struct Core<I: HidIo> {
    link: Link<I>,
    product: &'static Product,
    info: DeviceInfo,
    /// The controller's own name, for when no cooler names it.
    product_name: String,
    timing: Timing,
    found: Found,
    set: Arc<ComponentSet>,
    choices: Choices,
    plan: Plan,
    /// The DUO's owner chose Candela's colours for its ports.
    lit: bool,
    /// The fan headers (numbered from 1) of a CORE XT or a DUO the user marked as
    /// driving a pump.
    pump_marks: std::collections::BTreeSet<u8>,
    /// Candela put the controller in software mode (and hasn't handed it back).
    software: bool,
    /// The status the controller answered the last hand-back of [`Self::let_go`] with
    /// (`None`: none since it was opened, or that hand-back failed).
    back_status: Option<u8>,
    /// The last good answer.
    heard: Option<Instant>,
    colours_open: bool,
    /// After a failed take, when to try again.
    retake_at: Option<Instant>,
    /// Why the last take failed, for the calls until the next one; `None` while
    /// another program only kept the shared lock.
    take_error: Option<DeviceError>,
    /// Takes in a row that failed (a busy lock isn't one).
    failed_takes: u32,
    /// The colour stream as last sent, and when.
    shown: Option<(Vec<u8>, Instant)>,
    /// Duties of the channels under Candela's fan control, by channel id.
    duties: BTreeMap<String, f32>,
    /// Until when the pump runs at [`PUMP_START`]; `None` once fan control spoke.
    settle_until: Option<Instant>,
    /// The speeds as last written: (speed-table channel, percent).
    sent: Option<Vec<(u8, u8)>>,
    /// Speeds by speed-table channel and temperatures by sensor, and when read.
    rpm: Vec<u16>,
    temps: Vec<Option<f64>>,
    read_at: Option<Instant>,
    polled: Option<Instant>,
}

/// A property read while looking at the controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PropertyRead {
    Value(u32),
    /// The controller doesn't know it (status `05`, or the filler `a5 a5 a5 a5`).
    Unknown,
    /// No answer, or another status.
    Failed,
}

impl PropertyRead {
    fn value(self) -> Option<u32> {
        match self {
            PropertyRead::Value(v) => Some(v),
            PropertyRead::Unknown | PropertyRead::Failed => None,
        }
    }
}

/// Bytes as hex pairs, for the log: `00 08 00 0f`.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

/// The part of an endpoint's data its layout defines: the count and its entries
/// (the rest of a report can be left over from an older answer).
fn defined(endpoint: u8, data: &[u8]) -> &[u8] {
    let n = usize::from(data.first().copied().unwrap_or(0));
    let len = match endpoint {
        ep::LED_DETECT => 1 + 4 * n,
        ep::FAN_STATES => 1 + n,
        ep::SPEEDS | ep::LED_COUNTS => 1 + 2 * n,
        ep::TEMPERATURES => 1 + 3 * n,
        ep::LED_TYPES => (0..n).fold(1, |at, _| at + 1 + usize::from(data.get(at).copied().unwrap_or(0))),
        _ => data.len(),
    };
    &data[..len.min(data.len())]
}

/// Takes the counts measured in a later read of the LED detection for the channels
/// the earlier reads didn't measure (the first count measured stays).
fn merge_detected(detected: &mut Vec<Detected>, again: &[Detected], channels: usize) {
    if detected.len() < again.len() {
        detected.resize(again.len(), Detected::Nothing);
    }
    for (d, a) in detected.iter_mut().zip(again).take(channels) {
        if *d == Detected::Nothing {
            *d = *a;
        }
    }
}

impl<I: HidIo> Core<I> {
    /// Opens the controller: its firmware version, software mode, what it detects,
    /// the LED port types (rewritten when they don't match), then the start-up speeds
    /// (a DUO is handed straight back instead). On failure it is handed back.
    fn connect(
        io: I,
        product: &'static Product,
        mut info: DeviceInfo,
        out_len: usize,
        guard: Guard,
        timing: Timing,
        set: Arc<ComponentSet>,
    ) -> Result<Self, String> {
        let mut link = Link {
            io,
            guard,
            out_len,
            port_setup: product.lighting,
            colour_max: if product.lighting { usize::MAX } else { 0 },
            pump: false,
            pumps: Vec::new(),
        };
        let firmware = link.transaction(Link::firmware).map_err(|e| e.to_string())?;
        info.firmware = Some(firmware.to_string());
        let found = match Self::survey(&mut link, product, timing, &info.id) {
            Ok(found) => found,
            Err(e) => {
                let _ = link.transaction(|l| l.mode(&protocol::HARDWARE_MODE));
                return Err(format!("couldn't read what is connected to it: {e}"));
            }
        };
        // What the survey read: the start-up speeds follow the coolant.
        let (rpm, temps) = (found.rpm.clone(), found.temps.clone());
        let read_at = (!temps.is_empty()).then(Instant::now);
        let mut core = Self {
            link,
            product,
            product_name: info.name.clone(),
            info,
            timing,
            found,
            set,
            choices: Choices::default(),
            plan: Plan {
                ports: Vec::new(),
                model: Chain::new(product.catalog, Naming::Ports, Vec::new()).model(),
                notes: Vec::new(),
                ring: None,
            },
            lit: false,
            pump_marks: Default::default(),
            software: true,
            back_status: None,
            heard: Some(Instant::now()),
            colours_open: false,
            retake_at: None,
            take_error: None,
            failed_takes: 0,
            shown: None,
            duties: BTreeMap::new(),
            settle_until: Some(Instant::now() + SETTLE),
            sent: None,
            rpm,
            temps,
            read_at,
            polled: None,
        };
        core.rebuild();
        if !product.lighting {
            core.link.colour_max = 3 * core.total_leds();
        }
        core.link.pumps = core.pump_channels();
        core.info.kind = if core.pump_present() { DeviceKind::Cooler } else { DeviceKind::Fan };
        if core.hands_off() {
            // Nothing of it is managed yet: back to what is stored in it.
            core.let_go().map_err(|e| format!("couldn't hand it back to its stored settings: {e}"))?;
        } else {
            // Kept in software mode, it runs whatever its speed table holds (unknown
            // after power-up, or another program's last speeds): the start-up speeds
            // go out now, as soon as its fan headers are known, not only at the start
            // (third check, item 3 of 14.4 in the LCD description). A write that
            // fails is tried again; without them it is dropped, which hands it back.
            let mut tries = 0;
            while let Err(e) = core.send_speeds(true) {
                tries += 1;
                if tries == SPEED_TRIES {
                    return Err(format!("couldn't set its fans and pump: {e}"));
                }
                tracing::debug!("{LOG} ({}): the start-up speeds, try {tries}: {e}", core.info.id);
                std::thread::sleep(core.timing.retry);
            }
        }
        Ok(core)
    }

    /// Whether an ELITE LCD module is plugged in (the USB listing says): it names the
    /// cooler, sizes a ring that wasn't measured and puts a screen in the drawing.
    /// Any module listed counts, also with several controllers, where only one gets
    /// the screen (open question 14.3.1 of the LCD description).
    fn lcd_module_listed(&mut self, present: bool) {
        if self.found.lcd_module != present {
            self.found.lcd_module = present;
            self.rebuild();
        }
    }

    /// Reads property `p` while looking; the answer goes to the debug log.
    fn survey_property(link: &mut Link<I>, p: u8, who: &str) -> PropertyRead {
        let answer = match link.transaction(|l| l.exchange(&protocol::get(p))) {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("{LOG} ({who}): property {p:02x}: {e}");
                return PropertyRead::Failed;
            }
        };
        tracing::debug!("{LOG} ({who}): property {p:02x}: {}", hex(&answer[..answer.len().min(7)]));
        match protocol::reply(&answer) {
            Some(x) if x.status == protocol::OK => protocol::property_value(&x).map_or(PropertyRead::Unknown, PropertyRead::Value),
            Some(x) if x.status == protocol::UNSUPPORTED => PropertyRead::Unknown,
            _ => PropertyRead::Failed,
        }
    }

    /// Reads `endpoint` while looking; the answer (or the error) goes to the debug
    /// log with the time since the switch to software mode.
    fn survey_read(link: &mut Link<I>, endpoint: u8, dtype: [u8; 2], since: Instant, who: &str) -> CoreResult<Vec<u8>> {
        let read = link.transaction(|l| l.read_endpoint(endpoint, dtype));
        let ms = since.elapsed().as_millis();
        match &read {
            Ok(d) => tracing::debug!("{LOG} ({who}): endpoint {endpoint:02x} at {ms} ms: 00 08 00 {} {}", hex(&dtype), hex(defined(endpoint, d))),
            Err(e) => tracing::debug!("{LOG} ({who}): endpoint {endpoint:02x} at {ms} ms: {e}"),
        }
        read
    }

    /// The LED detection read again (a read that fails or makes no sense changes
    /// nothing).
    fn detect_again(link: &mut Link<I>, since: Instant, who: &str) -> Option<Vec<Detected>> {
        let data = Self::survey_read(link, ep::LED_DETECT, data_type::LED_DETECT, since, who).ok()?;
        protocol::parse_led_detect(&data).ok()
    }

    /// What the controller says is connected and set, with reads only (sections 7.2
    /// and 7.3 of `docs/protocols/corsair-commander-core-lcd.md`), apart from software
    /// mode and the LED port types, rewritten when they don't match. `who` names it
    /// in the log.
    fn survey(link: &mut Link<I>, product: &Product, timing: Timing, who: &str) -> CoreResult<Found> {
        // The properties: the mode (for the log), the pump port, the pump version and
        // the radiator. A read that fails is tried again in software mode.
        let mut props = Vec::new();
        if product.has_pump {
            for p in [prop::MODE, prop::PUMP_PORT, prop::PUMP_VERSION, prop::RADIATOR] {
                props.push((p, Self::survey_property(link, p, who)));
            }
        }
        link.transaction(|l| l.mode(&protocol::SOFTWARE_MODE))?;
        let switched = Instant::now();
        std::thread::sleep(timing.settle);
        if !product.lighting {
            return Self::survey_fans(link, timing);
        }
        for (p, read) in &mut props {
            if *read == PropertyRead::Failed {
                *read = Self::survey_property(link, *p, who);
            }
        }
        let value = |p: u8| props.iter().find(|(q, _)| *q == p).and_then(|(_, r)| r.value());
        let mut tries = 0;
        let detect = loop {
            match Self::survey_read(link, ep::LED_DETECT, data_type::LED_DETECT, switched, who) {
                Ok(d) => break d,
                Err(CoreError::Refused(_) | CoreError::Garbled(_)) if tries < 2 => {
                    tries += 1;
                    std::thread::sleep(timing.retry);
                }
                Err(e) => return Err(e),
            }
        };
        let mut found = Found {
            detected: protocol::parse_led_detect(&detect).map_err(CoreError::Garbled)?,
            radiator: value(prop::RADIATOR).map(|v| (v & 0xFFFF) as u16).filter(|&mm| mm > 0),
            pump_version: value(prop::PUMP_VERSION),
            pump_port: value(prop::PUMP_PORT),
            ..Found::default()
        };
        let fans = Self::survey_read(link, ep::FAN_STATES, data_type::FAN_STATES, switched, who)?;
        found.fans = protocol::parse_fan_states(&fans).map_err(CoreError::Garbled)?;
        // Speeds and temperatures: whether the pump turns, the coolant the start-up
        // speeds follow, and the log. A failed read only loses that.
        found.rpm = Self::survey_read(link, ep::SPEEDS, data_type::SPEEDS, switched, who)
            .ok()
            .and_then(|d| protocol::parse_speeds(&d).ok())
            .unwrap_or_default();
        found.temps = Self::survey_read(link, ep::TEMPERATURES, data_type::TEMPERATURES, switched, who)
            .ok()
            .and_then(|d| protocol::parse_temperatures(&d).ok())
            .unwrap_or_default();
        // What is set: a table that can't be read is rewritten.
        let current = Self::survey_read(link, ep::LED_TYPES, data_type::LED_TYPES, switched, who)
            .ok()
            .and_then(|d| protocol::parse_led_types(&d).ok())
            .unwrap_or_default();
        if !product.has_pump {
            found.counts = Self::survey_read(link, ep::LED_COUNTS, data_type::LED_COUNTS, switched, who)
                .ok()
                .and_then(|d| protocol::parse_led_counts(&d).ok())
                .unwrap_or_default();
        }
        found.pump = pump_state(product, &found);
        // An LCD head's ring may be measured later (section 8): the detection again
        // at 0.5 s and 2 s, keeping the first count each channel gets.
        if found.pump == Pump::Attached && !found.ring_measured() {
            for at in timing.ring_reads {
                std::thread::sleep(at.saturating_sub(switched.elapsed()));
                if let Some(again) = Self::detect_again(link, switched, who) {
                    merge_detected(&mut found.detected, &again, LED_CHANNELS);
                }
                if found.ring_measured() {
                    break;
                }
            }
        }
        let wanted = wanted_types(found.pump, &found.detected, &current);
        link.pump = found.pump == Pump::Attached;
        if current != wanted {
            link.transaction(|l| {
                l.write_endpoint(ep::LED_TYPES, &protocol::led_types(&wanted))?;
                // Its answer said "failed" on firmware 1.6 for iCUE too.
                l.exchange(&protocol::APPLY).map(drop)
            })?;
            found.rewrote = true;
            // The ring may be measured once channel 0 is set up as a pump head (7.3):
            // its count only, as the table now set is the one the fans follow.
            if found.pump == Pump::Attached && !found.ring_measured() {
                std::thread::sleep(timing.after_write);
                if let Some(again) = Self::detect_again(link, switched, who) {
                    merge_detected(&mut found.detected, &again, 1);
                }
            }
        }
        found.types = wanted;
        let ring = match found.detected.first() {
            Some(Detected::Leds(n)) => format!("{n} LEDs measured"),
            _ => "not measured".to_string(),
        };
        let shown = |v: Option<u32>| v.map_or_else(|| "unknown".to_string(), |v| v.to_string());
        tracing::info!(
            "{LOG} ({who}): pump {:?} (header 0 {}, {} rpm, pump port {}), pump version {}, radiator {} mm, ring {ring}, port types {}",
            found.pump,
            found.fans.first().map_or_else(|| "missing".to_string(), |s| format!("{s:02x}")),
            found.rpm.first().copied().unwrap_or(0),
            shown(found.pump_port),
            shown(found.pump_version),
            found.radiator.map_or_else(|| "unknown".to_string(), |r| r.to_string()),
            if found.rewrote { "rewritten" } else { "kept" },
        );
        Ok(found)
    }

    /// The DUO: its fan headers and the LEDs it counted on its ports (a read right
    /// after the switch may fail). Without the counts, only its fans are driven.
    fn survey_fans(link: &mut Link<I>, timing: Timing) -> CoreResult<Found> {
        let mut tries = 0;
        let fans = loop {
            match link.transaction(|l| l.read_endpoint(ep::FAN_STATES, data_type::FAN_STATES)) {
                Ok(d) => break d,
                Err(CoreError::Refused(_) | CoreError::Garbled(_)) if tries < 2 => {
                    tries += 1;
                    std::thread::sleep(timing.retry);
                }
                Err(e) => return Err(e),
            }
        };
        let fans = protocol::parse_fan_states(&fans).map_err(CoreError::Garbled)?;
        let detected = link
            .transaction(|l| l.read_endpoint(ep::LED_DETECT, data_type::LED_DETECT))
            .ok()
            .and_then(|d| protocol::parse_led_detect(&d).ok())
            .unwrap_or_default();
        Ok(Found {
            fans,
            detected,
            ..Found::default()
        })
    }

    fn rebuild(&mut self) {
        // With a cooler attached, the device is the cooler (section 10).
        self.info.name = (self.found.pump == Pump::Attached)
            .then(|| cooler_name(self.found.radiator, self.found.pump_version, self.found.lcd_module))
            .flatten()
            .unwrap_or_else(|| self.product_name.clone());
        self.plan = make_plan(self.product, &self.found, &self.set, &self.choices, &self.info.name);
    }

    /// The AIO is connected: what was read when it was opened says so, or the pump
    /// turns now.
    fn pump_present(&self) -> bool {
        self.product.has_pump
            && (self.found.pump == Pump::Attached || self.rpm.first().is_some_and(|&r| r > PUMP_TURNING))
    }

    /// The pump head's ring is set up but wasn't measured: its size is a choice.
    fn ring_unmeasured(&self) -> bool {
        self.plan.ring.is_some_and(|r| !matches!(r, Ring::Measured(_)))
    }

    /// The choice of the ring's size (offered while it isn't measured).
    fn ring_option(&self) -> DeviceOption {
        let default = ring_choice(default_ring(self.found.pump_version, self.found.lcd_module));
        let current = self.choices.ring.map_or(default, ring_choice);
        let names: Vec<&str> = RING_CHOICES.iter().map(|&(name, _)| name).collect();
        DeviceOption::choice(OPT_RING, "Pump head ring", RING_HELP, &names, current, default).in_group(OPTION_GROUP_LAYOUT)
    }

    /// What fan header `n` (from 1) of a CORE XT or a DUO drives: a fan or a pump.
    fn drives_option(&self, n: u8) -> DeviceOption {
        let current = if self.pump_marks.contains(&n) { DRIVES_PUMP } else { DRIVES_FAN };
        DeviceOption::choice(format!("fan{n}{OPT_DRIVES}"), format!("Fan header {n}"), DRIVES_HELP, &[DRIVES_FAN, DRIVES_PUMP], current, DRIVES_FAN)
            .in_group(OPTION_GROUP_LAYOUT)
    }

    /// The fan header whose [`Self::drives_option`] `key` is.
    fn drives_header(&self, key: &str) -> Option<u8> {
        if self.product.has_pump {
            return None;
        }
        (0..self.product.speed_channels()).map(|ch| self.product.header(ch)).find(|n| key == format!("fan{n}{OPT_DRIVES}"))
    }

    /// The choice between what is stored in the DUO and Candela's colours.
    fn mode_option(&self) -> DeviceOption {
        let current = if self.lit { MODE_CANDELA } else { MODE_OWN };
        DeviceOption::choice(OPT_MODE, "Lighting", MODE_HELP, &[MODE_OWN, MODE_CANDELA], current, MODE_OWN)
    }

    /// Software mode is ours and the controller answered lately.
    fn fresh(&self) -> bool {
        self.software && self.heard.is_some_and(|t| t.elapsed() < FRESH)
    }

    /// The controller is ours: fresh, with the colour stream open if it is lit.
    fn taken(&self) -> bool {
        self.fresh() && (self.colours_open || !self.lights())
    }

    /// Candela lights it: always, or on the DUO when its owner chose so and it counted
    /// LEDs on a port.
    fn lights(&self) -> bool {
        self.product.lighting || (self.lit && self.total_leds() > 0)
    }

    /// A DUO with none of its fans under fan control and its ports not lit: left alone
    /// in hardware mode, running what is stored in it.
    fn hands_off(&self) -> bool {
        !self.lights() && self.duties.is_empty()
    }

    /// The colour stream closed when the DUO's ports aren't lit any more but a fan of
    /// it is still managed; with the shared lock busy, the next keepalive tries again.
    fn close_unlit(&mut self) -> DeviceResult<()> {
        if self.lights() || !self.colours_open {
            return Ok(());
        }
        match self.link.transaction(|l| l.exchange(&protocol::close(protocol::COLOURS_HANDLE))) {
            Ok(_) => {
                self.colours_open = false;
                self.shown = None;
                Ok(())
            }
            Err(CoreError::Busy) => Ok(()),
            Err(e) => Err(self.lost(e)),
        }
    }

    /// Hands the DUO back to hardware mode when Candela holds it (and any of the
    /// family in the emergency service's rescue), noting the answer's status; with
    /// the shared lock busy, the next keepalive tries again.
    fn let_go(&mut self) -> CoreResult<()> {
        if !self.software {
            return Ok(());
        }
        let was_open = self.colours_open;
        // A hand-back that fails leaves no status.
        self.back_status = None;
        let status = self.link.transaction(|l| l.hardware_mode(was_open))?;
        self.back_status = Some(status);
        self.software = false;
        self.colours_open = false;
        self.shown = None;
        self.heard = None;
        self.sent = None;
        self.polled = None;
        Ok(())
    }

    /// [`Self::let_go`] as a device result. A hand-back that wasn't answered may not have
    /// got through: the controller stays marked as Candela's (though not fresh, so a take
    /// starts with software mode), and the next try, the stop or the drop sends it again.
    fn let_go_now(&mut self) -> DeviceResult<()> {
        match self.let_go() {
            Ok(()) | Err(CoreError::Busy) => Ok(()),
            Err(e @ CoreError::Io(DeviceError::Timeout)) => {
                let e = self.lost(e);
                self.software = true;
                self.heard = None;
                Err(e)
            }
            Err(e) => Err(self.lost(e)),
        }
    }

    /// Takes the controller unless it is ours already: software mode (unless it is
    /// known to be in it), the colour stream opened, a black first frame, every speed.
    fn take(&mut self) -> CoreResult<()> {
        if self.taken() {
            return Ok(());
        }
        if self.retake_at.is_some_and(|t| Instant::now() < t) {
            return Err(self.take_error.clone().map_or(CoreError::Busy, CoreError::Io));
        }
        self.retake_at = Some(Instant::now() + RETAKE_PAUSE);
        self.take_error = None;
        match self.take_now() {
            Ok(()) => {
                self.retake_at = None;
                self.failed_takes = 0;
                Ok(())
            }
            Err(CoreError::Busy) => Err(CoreError::Busy),
            Err(e) => {
                self.failed_takes += 1;
                let mut e = self.lost(e);
                if self.failed_takes >= GIVE_UP_AFTER && !matches!(e, DeviceError::Disconnected) {
                    tracing::debug!("{}: {} takes in a row failed: {e}", self.info.name, self.failed_takes);
                    e = DeviceError::NotAnswering(not_answering(&self.info.name));
                }
                self.take_error = Some(e.clone());
                Err(CoreError::Io(e))
            }
        }
    }

    /// [`Self::take`], at once.
    fn take_now(&mut self) -> CoreResult<()> {
        if !self.fresh() {
            self.link.transaction(|l| l.mode(&protocol::SOFTWARE_MODE))?;
            self.software = true;
            std::thread::sleep(self.timing.settle);
            self.colours_open = false;
            self.shown = None;
            self.sent = None;
        }
        if !self.lights() {
            self.heard = Some(Instant::now());
            return self.send_speeds(true);
        }
        self.link.transaction(Link::open_colours)?;
        self.colours_open = true;
        self.heard = Some(Instant::now());
        let leds = self.total_leds();
        if leds > 0 {
            let black = vec![0u8; 3 * leds];
            self.link.transaction(|l| l.write_colours(&black))?;
            self.shown = Some((black, Instant::now()));
            std::thread::sleep(self.timing.first_frame);
        }
        self.send_speeds(true)
    }

    /// Turns an error into the device's, and after one that says the controller isn't
    /// ours any more (a refused read, no answer), forgets what it showed so that the
    /// next frame takes it again and sends everything.
    fn lost(&mut self, e: CoreError) -> DeviceError {
        if matches!(e, CoreError::Refused(_) | CoreError::Io(DeviceError::Timeout)) {
            self.software = false;
            self.colours_open = false;
            self.shown = None;
            self.sent = None;
        }
        e.into()
    }

    /// Reads speeds and temperatures when a second has passed (which also keeps the
    /// controller in software mode), then sends speeds that changed with them.
    fn poll_due(&mut self) -> DeviceResult<()> {
        if self.polled.is_some_and(|t| t.elapsed() < POLL) {
            return Ok(());
        }
        self.polled = Some(Instant::now());
        match self.poll() {
            Ok(()) | Err(CoreError::Busy) => Ok(()),
            Err(e) => Err(self.lost(e)),
        }
    }

    fn poll(&mut self) -> CoreResult<()> {
        let (rpm, temps) = self.link.transaction(|l| {
            let rpm = l.read_endpoint(ep::SPEEDS, data_type::SPEEDS)?;
            let temps = l.read_endpoint(ep::TEMPERATURES, data_type::TEMPERATURES)?;
            Ok((rpm, temps))
        })?;
        self.rpm = protocol::parse_speeds(&rpm).map_err(CoreError::Garbled)?;
        self.temps = protocol::parse_temperatures(&temps).map_err(CoreError::Garbled)?;
        let now = Instant::now();
        self.read_at = Some(now);
        self.heard = Some(now);
        self.send_speeds(false)
    }

    fn fresh_readings(&self) -> bool {
        self.read_at.is_some_and(|t| t.elapsed() < STALE_READINGS)
    }

    /// Sensor `i` in °C, when fresh and believable.
    fn temperature(&self, i: usize) -> Option<f64> {
        let t = self.temps.get(i).copied().flatten().filter(|_| self.fresh_readings())?;
        TEMP_RANGE.contains(&t).then_some(t)
    }

    /// The coolant temperature (sensor 0 of a CORE with its AIO).
    fn coolant(&self) -> Option<f64> {
        self.pump_present().then(|| self.temperature(0)).flatten()
    }

    /// Whether speed-table channel `ch` is a fan header of a CORE XT or a DUO the user
    /// marked as driving a pump.
    fn marked_pump(&self, ch: u8) -> bool {
        !self.product.has_pump && self.pump_marks.contains(&self.product.header(ch))
    }

    /// The speed-table channels that drive a pump: the CORE's pump port, whatever was
    /// seen on it, the headers marked as a pump's.
    fn pump_channels(&self) -> Vec<u8> {
        (0..self.product.speed_channels())
            .filter(|&ch| if self.product.has_pump { ch == 0 } else { self.marked_pump(ch) })
            .collect()
    }

    /// The fan and pump channels, with their speed-table channel.
    fn controlled(&self) -> Vec<(u8, FanChannel)> {
        let mut out = Vec::new();
        for ch in 0..self.product.speed_channels() {
            if ch == 0 && self.product.has_pump {
                if self.pump_present() {
                    out.push((0, FanChannel::pump("pump", "Pump", PUMP_FLOOR)));
                }
                continue;
            }
            if self.found.fans.get(usize::from(ch)).is_some_and(|&s| self.product.fan_present(s)) {
                let n = self.product.header(ch);
                let (id, name) = (format!("fan{n}"), format!("Fan {n}"));
                out.push((
                    ch,
                    // A pump on a header of the XT or the DUO (third check: 14.4, item 4
                    // of the LCD description and question 34 of the coolers' one).
                    if self.marked_pump(ch) {
                        FanChannel::pump(id, name, PUMP_FLOOR)
                    } else {
                        FanChannel::fan(id, name, 1).with_min_duty(FAN_MIN_DUTY)
                    },
                ));
            }
        }
        // Every channel of the family is only ever handed back: stopping, dropping the
        // device and a lost controller all put it in its own (hardware) mode, where it
        // runs the speeds set in it (by iCUE or liquidctl: its hardware speed
        // settings, which Candela never writes), whatever speed was set last. So there
        // is no speed to choose for a stop, and the emergency service's log says
        // "handed back", not "at full speed" (third check, 14.4 item 2). The emergency
        // service's rescue is that hand-back, counted once answered with `00`
        // ([`Device::rescue_fans`]; 14.4 item 1:
        // `the_emergency_service_hands_the_cores_back_with_one_set`,
        // `the_emergency_service_hands_the_duo_back_with_one_set`).
        out.into_iter().map(|(ch, c)| (ch, c.always_handed_back().rescued_by_one_set())).collect()
    }

    /// Every header's speed: the user's, else the default; headers without a fan get
    /// the fans' default too, in case one wasn't seen. The pump port too while it is
    /// unsure what is on it (header 0 still starting up): the pump's default, never
    /// below its floor (iCUE names all seven channels in every write, connected or
    /// not, research note §5.3). Only a pump port known to be empty is left out.
    fn speed_vector(&self) -> Vec<(u8, u8)> {
        let coolant = self.coolant();
        let channels = self.controlled();
        let no_pump = self.product.has_pump && !self.pump_present() && self.found.pump != Pump::Unsure;
        (0..self.product.speed_channels())
            .filter(|&ch| !(ch == 0 && no_pump))
            .map(|ch| {
                // A header marked as a pump's is one also while no fan is seen on it.
                let pump = (ch == 0 && self.product.has_pump) || self.marked_pump(ch);
                let found = channels.iter().find(|(c, _)| *c == ch).map(|(_, f)| f);
                let duty = found
                    .and_then(|f| self.duties.get(&f.id).copied())
                    .unwrap_or_else(|| self.unknown_duty(pump, coolant));
                let limited = match found {
                    Some(f) => f.clamp(duty),
                    None if pump => duty.clamp(PUMP_FLOOR, 100.0),
                    None => duty.clamp(FAN_MIN_DUTY, 100.0),
                };
                (ch, limited.round() as u8)
            })
            .collect()
    }

    /// The speed of a channel without a duty from fan control: its default, the
    /// pump at [`PUMP_START`] while fan control hasn't spoken yet.
    fn unknown_duty(&self, pump: bool, coolant: Option<f64>) -> f32 {
        let default = default_duty(pump, coolant);
        if pump && self.settle_until.is_some_and(|t| Instant::now() < t) {
            default.max(PUMP_START)
        } else {
            default
        }
    }

    /// Writes the speeds when they changed (or always, with `force`).
    fn send_speeds(&mut self, force: bool) -> CoreResult<()> {
        let sets = self.speed_vector();
        if sets.is_empty() || (!force && self.sent.as_ref() == Some(&sets)) {
            return Ok(());
        }
        let had = self.sent.take();
        let written = self.link.transaction(|l| l.write_endpoint(ep::SET_SPEEDS, &protocol::speeds(&sets)));
        self.sent = match &written {
            Ok(()) => Some(sets),
            // Nothing was sent.
            Err(CoreError::Busy) => had,
            // It may have arrived: nobody knows which speeds the controller has.
            Err(_) => None,
        };
        written
    }

    /// Every header the speeds name at full speed, the speed message every opening
    /// sends: the emergency service's rescue after a hand-back the controller didn't
    /// take. Having taken it, the controller is in software mode, so dropping it hands
    /// it back once more. One that doesn't get through only goes to the log: the
    /// next try sends the hand-back again.
    fn full_speed(&mut self) {
        let full: Vec<(u8, u8)> = self.speed_vector().into_iter().map(|(ch, _)| (ch, 100)).collect();
        if full.is_empty() {
            return;
        }
        match self.link.transaction(|l| l.write_endpoint(ep::SET_SPEEDS, &protocol::speeds(&full))) {
            Ok(()) => {
                self.software = true;
                self.sent = Some(full);
            }
            Err(e) => tracing::debug!("{LOG} ({}): full speed after a hand-back it didn't take: {e}", self.info.id),
        }
    }

    /// Sends `rgb` when it differs from what was last sent, or that was a while ago.
    fn show(&mut self, rgb: Vec<u8>) -> CoreResult<()> {
        if rgb.is_empty() {
            return Ok(());
        }
        let same = self.shown.as_ref().is_some_and(|(s, at)| *s == rgb && at.elapsed() < REFRESH);
        if same {
            return Ok(());
        }
        self.link.transaction(|l| l.write_colours(&rgb))?;
        self.shown = Some((rgb, Instant::now()));
        Ok(())
    }

    /// Hands the controller back: the colour stream closed, hardware mode. It counts
    /// as handed back only once the controller answered: until then a stop or the
    /// drop tries again.
    fn hand_back(&mut self) -> CoreResult<()> {
        let was_open = self.colours_open;
        self.link.transaction(|l| l.hardware_mode(was_open))?;
        self.software = false;
        self.colours_open = false;
        self.shown = None;
        self.sent = None;
        self.heard = None;
        Ok(())
    }
}

impl<I: HidIo> Device for Core<I> {
    fn facts(&self) -> candela_core::Facts {
        // With a pump, its first probe is the coolant's.
        candela_core::Facts { coolant: self.product.has_pump, ..Default::default() }
    }

    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    /// What it measured on each port and fan header when Candela opened it (the
    /// reads of section 7 of the LCD description, done at open: asking again would
    /// mean taking the controller again, so the button reports those).
    fn detection(&self) -> candela_core::attached::Detection {
        candela_core::attached::Detection::READS
    }

    fn detect_attached(&mut self) -> DeviceResult<candela_core::attached::Attached> {
        use candela_core::attached::{Attached, AttachedChannel, AttachedFan, FanFound};
        let found = &self.found;
        let mut out = Attached::default();
        if self.product.lighting {
            for (ch, detected) in found.detected.iter().enumerate() {
                let name = match ch {
                    0 if self.product.has_pump => "Pump head".to_string(),
                    0 => "3-pin RGB port".to_string(),
                    n => format!("RGB port {n}"),
                };
                out.channels.push(match detected {
                    Detected::Leds(n) => AttachedChannel::of(name, Vec::new()).with_leds(usize::from(*n)),
                    Detected::Nothing if ch == 0 && self.product.has_pump && found.pump == Pump::Attached => {
                        AttachedChannel::unknown(name)
                    }
                    Detected::Nothing => AttachedChannel::of(name, Vec::new()),
                });
            }
        }
        if !self.product.lighting {
            for (n, detected) in (1..).zip(&found.detected) {
                let port = AttachedChannel::of(format!("ARGB port {n}"), Vec::new());
                out.channels.push(match detected {
                    Detected::Leds(leds) => port.with_leds(usize::from(*leds)),
                    Detected::Nothing => port,
                });
            }
        }
        for (i, &state) in found.fans.iter().enumerate() {
            let pump = i == 0 && self.product.has_pump;
            let what = if pump {
                if found.pump == Pump::Attached { FanFound::Pump } else { FanFound::Nothing }
            } else if state == HEADER_STARTING {
                FanFound::Detecting
            } else if self.product.present.contains(&state) {
                if u8::try_from(i).is_ok_and(|ch| self.marked_pump(ch)) { FanFound::Pump } else { FanFound::Fan }
            } else {
                FanFound::Nothing
            };
            let name = if pump { "Pump".to_string() } else if self.product.has_pump { format!("Fan {i}") } else { format!("Fan {}", i + 1) };
            out.fans.push(AttachedFan::new(name, what));
        }
        out.notes.push("As the controller reported it when Candela opened it; turn the device off and on to look again.".into());
        if self.product.has_pump && found.pump == Pump::Attached && !found.ring_measured() {
            out.notes.push("The pump head's ring wasn't measured: its size is set on the LED layout tab (Check the ring size).".into());
        }
        Ok(out)
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.plan.model.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        (self.product.lighting || self.total_leds() > 0).then(|| self.plan.model.drawing.clone())
    }

    fn capabilities(&self) -> Capabilities {
        // Reads every second keep the controller in software mode; the worker's
        // keepalive comes every half of this.
        if !self.product.lighting {
            let mut caps = if self.total_leds() > 0 {
                Capabilities::live(self.product.max_fps)
            } else {
                Capabilities {
                    output: OutputMode::EffectsOnly,
                    keepalive_ms: None,
                    notes: Vec::new(),
                }
            }
            .with_keepalive(Duration::from_secs(2));
            for note in &self.plan.notes {
                caps = caps.with_note(note.clone());
            }
            return caps
                .with_note(DUO_FANS_NOTE)
                .with_note(DUO_LIGHTING_NOTE)
                .with_note(ICUE_NOTE);
        }
        let mut caps = Capabilities::live(self.product.max_fps).with_keepalive(Duration::from_secs(2));
        if !self.controlled().is_empty() {
            caps = caps.with_note(FANS_NOTE);
        }
        if self.found.rewrote {
            caps = caps.with_note(REWROTE_NOTE);
        }
        if let Some(ring) = self.plan.ring
            && let Some(note) = ring_note(&self.info.name, ring, self.found.pump_version, self.found.lcd_module)
        {
            caps = caps.with_note(note);
        }
        for note in &self.plan.notes {
            caps = caps.with_note(note.clone());
        }
        caps.with_note(ICUE_NOTE)
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.retake_at = None;
        if self.settle_until.is_some() {
            self.settle_until = Some(Instant::now() + SETTLE);
        }
        if self.hands_off() {
            return self.let_go_now();
        }
        match self.take() {
            Ok(()) => {}
            // Another program holds the shared lock: the first frame takes it.
            Err(CoreError::Busy) => return Ok(()),
            Err(e) => return Err(self.lost(e)),
        }
        self.polled = None;
        self.poll_due()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let total = self.total_leds();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!("expected {total} colours, got {}", colors.len())));
        }
        if self.hands_off() {
            return Ok(());
        }
        self.close_unlit()?;
        match self.take() {
            Ok(()) => {}
            Err(CoreError::Busy) => return Ok(()),
            Err(e) => return Err(self.lost(e)),
        }
        if !self.lights() {
            return self.poll_due();
        }
        let rgb: Vec<u8> = colors.iter().flat_map(|c| [c.r, c.g, c.b]).collect();
        match self.show(rgb) {
            Ok(()) | Err(CoreError::Busy) => {}
            Err(e) => return Err(self.lost(e)),
        }
        self.poll_due()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        if self.hands_off() {
            return self.let_go_now();
        }
        self.close_unlit()?;
        match self.take() {
            Ok(()) => {}
            Err(CoreError::Busy) => return Ok(()),
            Err(e) => return Err(self.lost(e)),
        }
        // The last frame again when it is due (firmware 2.11 goes dark without).
        if let Some((rgb, _)) = self.shown.clone() {
            match self.show(rgb) {
                Ok(()) | Err(CoreError::Busy) => {}
                Err(e) => return Err(self.lost(e)),
            }
        }
        self.poll_due()
    }

    /// None from the service: the frames its keepalive brings go out again every
    /// 3 s anyway ([`REFRESH`]).
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut out = Vec::new();
        if self.ring_unmeasured() {
            out.push(self.ring_option());
        }
        if !self.product.lighting && !self.plan.ports.is_empty() {
            out.push(self.mode_option());
        }
        for p in &self.plan.ports {
            if p.choices.len() < 2 {
                continue;
            }
            let names: Vec<String> = p.choices.iter().map(|c| choice_name(c, &p.choices)).collect();
            let current = choice_name(&p.layout, &p.choices);
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let label = match p.channel {
                0 => "Pump head".to_string(),
                n if !self.product.lighting => format!("Device on ARGB port {n}"),
                n => format!("Device on RGB port {n}"),
            };
            out.push(
                DeviceOption::choice(format!("{OPT_LAYOUT}{}", p.channel), label, LAYOUT_HELP, &refs, &current, &names[0])
                    .in_group(OPTION_GROUP_LAYOUT),
            );
        }
        // What each fan header of the XT or the DUO drives, also one without a fan
        // seen on it: a mark set before must hold once a fan shows.
        if !self.product.has_pump {
            out.extend((0..self.product.speed_channels()).map(|ch| self.drives_option(self.product.header(ch))));
        }
        out
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        if key == OPT_RING {
            // Kept while the ring is measured too (it then changes nothing), so a
            // saved size is always restored without complaint.
            let value = self.ring_option().check(value)?;
            self.choices.ring = value.as_str().and_then(ring_leds);
            self.rebuild();
            return Ok(());
        }
        if key == OPT_MODE && !self.product.lighting {
            // Kept with no LEDs counted too (it then changes nothing).
            let value = self.mode_option().check(value)?;
            self.lit = value.as_str() == Some(MODE_CANDELA);
            // On: the next frame or keepalive takes the ports.
            return if self.hands_off() { self.let_go_now() } else { self.close_unlit() };
        }
        if let Some(n) = self.drives_header(key) {
            let value = self.drives_option(n).check(value)?;
            if value.as_str() == Some(DRIVES_PUMP) {
                self.pump_marks.insert(n);
            } else {
                self.pump_marks.remove(&n);
            }
            self.link.pumps = self.pump_channels();
            if !self.software || self.hands_off() {
                return Ok(());
            }
            // While Candela holds it (also between the opening and the start), a pump
            // is raised to its floor at once.
            return match self.send_speeds(false) {
                Ok(()) | Err(CoreError::Busy) => Ok(()),
                Err(e) => Err(self.lost(e)),
            };
        }
        let channel = key
            .strip_prefix(OPT_LAYOUT)
            .and_then(|c| c.parse::<u8>().ok())
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let checked = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))
            .and_then(|o| o.check(value));
        let value = match checked {
            Ok(v) => v,
            // While the ring isn't measured, the pump head's layouts follow the size
            // chosen for it, which is restored after this (options come back in key
            // order): the layout is kept for when that size offers it.
            Err(_) if channel == 0 && self.ring_unmeasured() && value.is_string() => value.clone(),
            Err(e) => return Err(e),
        };
        self.choices.layouts.insert(channel, value.as_str().unwrap_or_default().to_string());
        self.rebuild();
        Ok(())
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        self.controlled().into_iter().map(|(_, ch)| ch).collect()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let ch = self
            .fan_channels()
            .into_iter()
            .find(|c| c.id == channel)
            .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))?;
        // Fan control has spoken: the user's settings are known from now on.
        self.settle_until = None;
        match set {
            FanSet::Duty(d) => {
                let duty = ch.clamp(d);
                self.duties.insert(ch.id, duty);
            }
            // A header can't be handed back alone: back to the default.
            FanSet::Hardware | FanSet::Release => {
                self.duties.remove(&ch.id);
            }
        }
        if self.hands_off() {
            // Its last managed fan let go, its ports not lit: the stored settings run
            // again.
            return self.let_go_now();
        }
        if !self.taken() {
            if self.product.lighting {
                // A controller that isn't taken runs its own settings, or falls back to
                // them.
                if !self.software && !matches!(set, FanSet::Duty(_)) {
                    return Ok(());
                }
                // The next frame takes it; until then, why the last take failed.
                return self.take_error.clone().map_or(Ok(()), Err);
            }
            // The DUO is taken when fan control first manages one of its fans.
            return match self.take() {
                Ok(()) | Err(CoreError::Busy) => Ok(()),
                Err(e) => Err(self.lost(e)),
            };
        }
        match self.send_speeds(false) {
            Ok(()) | Err(CoreError::Busy) => Ok(()),
            Err(e) => Err(self.lost(e)),
        }
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        // A failed read shows as missing readings; frames report the error. A
        // controller left alone, or not taken yet, isn't read: a read needs software
        // mode.
        if self.product.lighting || (!self.hands_off() && self.software) {
            let _ = self.poll_due();
        }
        let sent: BTreeMap<u8, u8> = self.sent.iter().flatten().copied().collect();
        let fresh = self.fresh_readings();
        self.controlled()
            .into_iter()
            .map(|(c, ch)| {
                // At or below the noise floor it is stopped: 0, not "no reading", so
                // a stopped pump or fan sets off the stall checks (iCUE LINK and the
                // SL-INF report 0 too). Stale readings are none.
                let speed = self
                    .rpm
                    .get(usize::from(c))
                    .copied()
                    .filter(|_| fresh)
                    .map(|r| if r > RPM_NOISE { u32::from(r) } else { 0 });
                FanReading::new(ch.id, speed, sent.get(&c).map(|&p| f32::from(p)))
            })
            .collect()
    }

    /// The emergency service's rescue, the same for the whole family: the hand-back
    /// to its own (hardware) mode, where it runs the fan settings stored in it, of
    /// every header at once (third check, 14.4 item 1 of the LCD description). Full
    /// speed can't be held instead: a speed needs software mode, where the stored
    /// settings don't run, and dropping the device hands it back. Opened afresh, a
    /// COMMANDER CORE, CORE (2022) or CORE XT holds the start-up speeds in software
    /// mode, and a DUO was handed straight back. So a channel is done once the
    /// controller answered a hand-back with `00` since it was opened; otherwise (or
    /// while Candela holds it) the hand-back goes out here as at a stop, the colour
    /// stream closed first if it is open, and its answer counts. Nothing else is sent,
    /// unless that hand-back went out and wasn't answered with `00`: then every header
    /// gets full speed ([`Self::full_speed`]) before the next try, so a controller
    /// that never takes it isn't left at the start-up speeds of the fresh opening.
    fn rescue_fans(&mut self, sets: &[(String, FanSet)]) -> Vec<(String, DeviceResult<()>)> {
        let product = self.product;
        let headers: Vec<String> = (0..product.speed_channels())
            .map(|ch| if ch == 0 && product.has_pump { "pump".to_string() } else { format!("fan{}", product.header(ch)) })
            .collect();
        let known = |id: &String| headers.contains(id);
        let back_already = !self.software && self.back_status == Some(protocol::OK);
        let back = if back_already || !sets.iter().any(|(id, _)| known(id)) {
            Ok(())
        } else {
            // Nobody knows its mode now: the hand-back goes out whatever was sent before.
            self.software = true;
            let (back, tried) = match self.let_go() {
                Ok(()) => match self.back_status {
                    Some(protocol::OK) => (Ok(()), true),
                    s => (
                        Err(DeviceError::Protocol(format!(
                            "the controller answered the hand-back with status {:02x}",
                            s.unwrap_or_default()
                        ))),
                        true,
                    ),
                },
                // Another program kept the shared lock: nothing went out.
                Err(CoreError::Busy) => (Err(DeviceError::from(CoreError::Busy)), false),
                // Its write failed, or it wasn't answered.
                Err(e) => (Err(self.lost(e)), true),
            };
            if back.is_err() && tried {
                self.full_speed();
            }
            back
        };
        sets.iter()
            .map(|(id, _)| {
                let r = if known(id) {
                    back.clone()
                } else {
                    Err(DeviceError::Unsupported(format!("no fan channel {id}")))
                };
                (id.clone(), r)
            })
            .collect()
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let names: [(&str, &str); 2] = if self.product.has_pump {
            [("coolant", "Coolant"), ("probe", "Temperature probe")]
        } else {
            [("probe1", "Temperature probe 1"), ("probe2", "Temperature probe 2")]
        };
        names
            .iter()
            .enumerate()
            .filter_map(|(i, (key, label))| {
                let t = self.temperature(i)?;
                Some(SensorReading::new(
                    format!("{}/{key}", self.info.id),
                    self.info.name.clone(),
                    SensorKind::Temperature,
                    *label,
                    t,
                ))
            })
            .collect()
    }

    fn sleep_lighting(&self) -> candela_core::SleepLighting {
        // Without the host it soon goes back to the lighting stored in it, which only
        // iCUE writes (see "What is never sent").
        candela_core::SleepLighting::none(candela_core::sleep::NOTE_FALLS_BACK)
    }

    /// Hands the controller back (a DUO left alone has nothing to hand back). While
    /// another program keeps the shared lock, nothing went out: it tries again
    /// ([`BACK_TRIES`]). A hand-back that didn't get through is the error, and
    /// dropping the device tries once more.
    fn stop(&mut self) -> DeviceResult<()> {
        let mut tries = 0;
        loop {
            tries += 1;
            let back = if self.product.lighting { self.hand_back() } else { self.let_go() };
            match back {
                Err(CoreError::Busy) if tries < BACK_TRIES => std::thread::sleep(self.timing.retry),
                back => return back.map_err(Into::into),
            }
        }
    }
}

impl<I: HidIo> Drop for Core<I> {
    /// A controller taken (opened, never started, not stopped, or not handed back by
    /// its stop) is handed back.
    fn drop(&mut self) {
        if self.software {
            let _ = self.hand_back();
        }
    }
}

/// Opens one matched interface: the controller with what is plugged into it, and
/// notes about what can't be lit.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> (Result<Box<dyn Device>, String>, Vec<String>) {
    // The entry's id, not the device's: a device rule opens a new id as the device
    // it names.
    let pid = entry.pid.unwrap_or(info.product_id());
    let Some(product) = product_for(pid) else {
        return (Err(format!("{DRIVER}: unknown product id {pid:04x}")), Vec::new());
    };
    let io = match hid_util::open_device(api, info) {
        Ok(io) => io,
        Err(e) => return (Err(e), Vec::new()),
    };
    // The report length differs by product and firmware: the descriptor says it.
    let mut desc = [0u8; 4096];
    let out_len = io
        .get_report_descriptor(&mut desc)
        .ok()
        .and_then(|n| protocol::report_lengths(&desc[..n]))
        .map(|(out, _)| out)
        .filter(|&n| (16..=4096).contains(&n))
        .unwrap_or_else(|| product.fallback_out_len());
    let serial = info
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let device_info = DeviceInfo {
        id: hid_util::device_id(DRIVER, info),
        name: entry.name.to_string(),
        vendor: entry.vendor.to_string(),
        kind: DeviceKind::Fan,
        driver: DRIVER.to_string(),
        location: info.path().to_string_lossy().into_owned(),
        serial,
        firmware: None,
        product: Some(product.catalog.to_string()),
    };
    // An ELITE LCD module is a USB device of its own beside the controller (section
    // 2.3 of the LCD description): whether one is listed names the cooler and sizes
    // a ring that wasn't measured. Listing reads descriptors only.
    let modules: Vec<&hidapi::DeviceInfo> = api
        .device_list()
        .filter(|d| d.vendor_id() == 0x1B1C && LCD_MODULES.contains(&d.product_id()))
        .collect();
    if product.has_pump && tracing::enabled!(tracing::Level::DEBUG) {
        // The USB hub each hangs off: how the service pairs a module (section 7.5).
        let hub = |path: &str| hid_util::usb_hub_of_path(path).unwrap_or_else(|| "unknown".to_string());
        for m in &modules {
            let path = m.path().to_string_lossy();
            tracing::debug!(
                "{LOG} ({}): LCD module 1b1c:{:04x}, serial {}, at {path}, hub {}",
                device_info.id,
                m.product_id(),
                m.serial_number().unwrap_or("none"),
                hub(&path)
            );
        }
        tracing::debug!(
            "{LOG} ({}): the controller is at {}, hub {}",
            device_info.id,
            device_info.location,
            hub(&device_info.location)
        );
    }
    match Core::connect(io, product, device_info, out_len, Guard::new(), Timing::REAL, component::registry()) {
        Ok(mut core) => {
            core.lcd_module_listed(product.has_pump && !modules.is_empty());
            let notes = core.plan.notes.clone();
            (Ok(Box::new(core)), notes)
        }
        Err(e) => (Err(e), Vec::new()),
    }
}

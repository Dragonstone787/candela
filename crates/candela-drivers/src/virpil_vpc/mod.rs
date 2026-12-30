//! VIRPIL Controls (VPC) joysticks, throttles and panels: the live RGB indicator
//! LEDs of grips (through the stick base they sit on), of the MongoosT-50CM2 and
//! CM3 throttles, and of Control Panel #1 and #2 and the SharKa-50, also chained
//! behind another device's OUT/AUX port.
//!
//! **Experimental.** One owner has run it on two WarBRD-D stick bases (Windows);
//! the grip maps, the firmware boundary below and the rate are still unconfirmed.
//!
//! # Clean room
//!
//! Built from Candela's protocol description, `docs/protocols/virpil-vpc.md`, and
//! Candela's own code only. Section numbers in comments are that description's;
//! "question N" is one of its open questions (section 14).
//!
//! # What it sends
//!
//! Feature report 0x02, 38 bytes, on the vendor collection FF00:0001 of vendor
//! 0x3344 and nowhere else (sections 2 and 3). Every device is matched by that
//! collection, never by its product id, which the user can change (2.1). Every
//! report goes through one allow-list (`gate.rs`) right before the only write
//! ([`Port::send`]); there are two messages (section 6):
//!
//! - the LED report: `02`, the group, `00 00 00`, one byte per slot (`00` leaves
//!   the LED as it is, `80 + R + 4G + 16B` with each channel 0 to 3 sets it), `F0`.
//!   Each frame sends one report per group whose colours changed, with only the
//!   changed slots filled (7, "each frame"), at most one per group every 40 ms
//!   (section 8) and at the rate the user sets (25 a second by default, the rate
//!   section 8 knows to work). The 40 ms count from the start of one write to the
//!   start of the next, and a frame that comes a little sooner waits out the rest
//!   rather than being held back, so a group really gets the chosen rate and
//!   always the newest colours. Every 10 seconds the debug log says how many
//!   reports went out a second, how long the writes took, how many frames came
//!   and how many of them changed nothing on the device, and how long frames
//!   waited for the 40 ms;
//! - the hand-back, `02 64` with every slot zero, at stop: the device shows the
//!   colours its profile stores again (7, "stop").
//!
//! Nothing is read: the model, the hand and the firmware date come from the USB
//! strings (2.2). What grip a base has and how it is set up are only in the
//! device's settings memory, which Candela doesn't read (sections 10 and 11).
//! Nothing is ever saved: the settings channel that shares report
//! 0x02 (reads, writes and the save), the calibration pages, the shift report and
//! firmware are not on the allow-list (section 11). There is no "save colours"
//! option.
//!
//! # Colours
//!
//! Each channel has four levels (off, about 25 %, 50 % and 100 %, section 5), 64
//! colours in all: Candela's colours go to the nearest level per channel. Fades
//! show as steps, and frames whose colours round to what the device shows send
//! nothing.
//!
//! # Layouts
//!
//! From the product string, else the product id (section 2.3), else the on-board
//! group's 20 slots in a row; the user can pick another in LED layout. The
//! throttle and panel maps are section 9's. A panel on the OUT/AUX port is chosen
//! in LED layout and lit in group 0x67.
//!
//! Grips come in two layouts. A one-LED grip (Constellation Alpha, WarBRD) is
//! slot 1 of group 0x65, which lights it on old and new firmware alike (section
//! 4); on newer firmware that report paints every LED one colour, so a grip of
//! several LEDs shows one colour, and a grip set up as a board may not light at
//! all. A grip of several LEDs (Alpha Prime, AeroMax, others) is a row of the
//! slots of group 0x67 (20) or 0x68 (10, or 20 on newer firmware), named by
//! slot: nobody knows their order (questions 2 and 15), so the user maps them with
//! the LED walk. A stick base gets the one-LED grip by default, unless its
//! firmware date is 2026-10-27 or later ([`layout::NEWER_FROM`]: the date VIRPIL
//! renumbered its LEDs, section 4), where it gets the grip of several LEDs in
//! group 0x67. Section 4 has no firm boundary, so the device's notes show the date
//! and say how to switch. The Alpha Prime starts in 0x68 only on firmware known to
//! be older; the AeroMax's grip is slave board 1 (2.3), 0x67.
//!
//! # Not done (open questions)
//!
//! - VIRPIL's VPC Configuration Tool shares report 0x02 for its saves; Candela
//!   should pause while it runs, but its process name isn't known (question 7), so
//!   the device's notes ask the user to close it.
//! - Grip slots 2 to 4 of group 0x65 (question 11) and the groups 0x69 and 0x6A
//!   (question 9) are not on the allow-list.
//!
//! # Tests on the hardware (questions 5, 6 and 17)
//!
//! The owner's two stick bases took 25 reports a second but showed about 10
//! changes a second (section 8). Three options let the description's candidate
//! changes be tried without a new build, each off by default:
//!
//! - "Grip LED command": a one-LED grip as group 0x67, slot 1, the grip command
//!   of 2026 firmware (section 4, question 17), instead of 0x65, slot 1. Older
//!   firmware takes 0x67 for a chained panel, and section 4 knows no firm date, so
//!   0x65 stays the default; a chained panel is left out while the grip uses 0x67;
//! - "Report length": 37 bytes, without the F0 (questions 5 and 6 c). The
//!   allow-list then lets exactly those 37 bytes out and no 38-byte report;
//! - "Rate test" (`rate_test.rs`): every slot of the first group white and off
//!   at 5 to 25 reports a second, three seconds each, or at one of those rates
//!   until another is picked, announced in the log (question 6 d).
//!
//! The rate goes down to 1 a second in tenths, so it can be capped at 10, 12.5
//! or 16.7 where the test shows the LEDs stop following.

mod gate;
mod layout;
mod rate_test;
#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo, classify};
use candela_core::device::OPTION_GROUP_OUTPUT;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_LAYOUT, Resend, Rgb, ZoneInfo,
};
use gate::{END, FIRST_SLOT, Gate, LEN, REPORT_ID};
use hidapi::HidApi;
use layout::{
    Certainty, Firmware, GROUP_BOARD_1, GROUP_EXTENDED, GROUP_GRIP, GROUP_HAND_BACK, Hand, Lane,
    Model, Panel, Recognised,
};
use rate_test::{Ended, Plan, RateTest, lock};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "virpil_vpc";

/// Every VPC device's settings and LED collection: vendor 0x3344, usage page
/// 0xFF00, usage 0x01, any product id (section 2.1).
pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "VIRPIL Controls",
    name: "VPC joystick, throttle or panel",
    vid: layout::VIRPIL,
    pid: None,
    interface: None,
    usage_page: Some(layout::PAGE_VENDOR),
    usage: Some(layout::USAGE_LEDS),
    collection: None,
    experimental: true,
}];

/// A report as it goes out, report id first.
type Report = [u8; LEN];

/// Its option keys.
const OPTION_LAYOUT: &str = "layout";
const OPTION_CHAINED: &str = "chained_panel";
const OPTION_GRIP: &str = "grip_led";
/// The grip group's key: named after the Alpha Prime, the first grip that used
/// it, and kept so saved choices come back.
const OPTION_GRIP_GROUP: &str = "prime_group";
const OPTION_RATE: &str = "updates_per_second";
const OPTION_GRIP_COMMAND: &str = "grip_command";
const OPTION_REPORT_LENGTH: &str = "report_length";
const OPTION_RATE_TEST: &str = "rate_test";

/// The rate test's choices: off, every rate in turn, or one rate held until
/// another is picked ([`rate_test::STEPS`], in that order), so the user can
/// switch between two and compare them by eye.
const RATE_TESTS: [&str; 8] = [
    "Off",
    "All rates, 3 s each (about 18 s)",
    "Hold 5 a second",
    "Hold 10 a second",
    "Hold 12.5 a second",
    "Hold 16.7 a second",
    "Hold 20 a second",
    "Hold 25 a second",
];

/// The two forms of a one-LED grip's report (section 4, question 17): 0x65,
/// slot 1, on every firmware, and 0x67, slot 1, the grip command of 2026
/// firmware, which older firmware takes for a chained panel.
const GRIP_COMMANDS: [(u8, &str); 2] = [
    (GROUP_GRIP, "Group 65, slot 1 (any firmware)"),
    (
        GROUP_BOARD_1,
        "Group 67, slot 1 (the grip command of 2026 firmware; a test)",
    ),
];

/// The report's two lengths: 38 bytes with the F0 (section 3), and 37 without it,
/// the test of questions 5 and 6 c.
const REPORT_LENGTHS: [&str; 2] = [
    "38 bytes, with the end marker",
    "37 bytes, without the end marker (a test)",
];

/// Section 8: one report per group every 40 ms (25 a second) is known to work, and
/// nothing about more. The user's rate is at most that, and that by default.
const MIN_GAP: Duration = Duration::from_millis(40);
const MAX_RATE: f64 = 25.0;
const DEFAULT_RATE: f64 = 25.0;
/// Tenths, so the rates of question 6 d (12.5 and 16.7 a second) can be set.
const RATE_STEP: f64 = 0.1;

/// Section 8: after a failed write, wait 500 ms before the next; after three in a
/// row, give the device up until it comes back.
const RETRY_AFTER: Duration = Duration::from_millis(500);
const MAX_FAILURES: u32 = 3;

/// How often the log says how many reports really went out (debug level).
const STATS_EVERY: Duration = Duration::from_secs(10);

/// The two groups a grip of several LEDs may be in (sections 4 and 9.2): slave
/// board 1 first, where newer firmware puts a grip on a board port.
const GRIP_GROUPS: [(u8, &str); 2] = [
    (
        GROUP_BOARD_1,
        "Group 67: slave board 1 (newer firmware; the AeroMax grip)",
    ),
    (
        GROUP_EXTENDED,
        "Group 68: slave board 2 (newer firmware), extended grip LEDs (older)",
    ),
];

/// What to do when a grip shows one colour for all its LEDs or doesn't light, in
/// order: the Configuration Tool shares the report (section 12), the firmware's
/// own indication overrides live colours (section 12), the group depends on the
/// firmware and the grip's setup (section 4), and only the LED walk shows the
/// slots (section 7, questions 2 and 15).
const GRIP_STEPS: &str = "1. Close the VPC Configuration Tool while Candela runs. \
    2. Turn off the firmware's own LED indication for the grip's LEDs (button, shift \
    and other indication in that tool's LED settings, saved there while Candela is \
    stopped): it overrides Candela's colours. 3. In LED layout, pick \"Stick with a \
    grip of several LEDs\" and Grip LED group 67. 4. Run the LED walk to see which \
    slot is which LED. If nothing lights in group 67, try group 68.";

/// The group choices' names in earlier versions, so saved choices come back.
const OLD_GRIP_GROUPS: [(u8, &str); 2] = [
    (
        GROUP_EXTENDED,
        "Group 68: extended grip LEDs (older firmware), board 2 (newer)",
    ),
    (GROUP_BOARD_1, "Group 67: board 1 (newer firmware)"),
];

/// The waits of section 8, zero in most tests.
#[derive(Clone, Copy, Debug)]
struct Timing {
    min_gap: Duration,
    retry_after: Duration,
}

impl Timing {
    const REAL: Timing = Timing {
        min_gap: MIN_GAP,
        retry_after: RETRY_AFTER,
    };
    #[cfg(test)]
    const ZERO: Timing = Timing {
        min_gap: Duration::ZERO,
        retry_after: Duration::ZERO,
    };
}

/// Where the driver's time comes from: the system's clock, or a fake one in the
/// tests, whose naps move it on without waiting. Shared with the rate test's
/// thread.
trait Clock: Send + Sync {
    fn now(&self) -> Instant;
    fn sleep(&self, d: Duration);
}

struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
    fn sleep(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// Reports that went out and how long their writes took, for the debug log line
/// every [`STATS_EVERY`]: the rate the device really gets. With the frames that
/// came, those that sent nothing (their colours round to what the device shows),
/// and the time frames waited for the 40 ms.
struct Stats {
    since: Instant,
    reports: u32,
    writing: Duration,
    longest: Duration,
    frames: u32,
    unchanged: u32,
    waiting: Duration,
}

impl Stats {
    fn new(now: Instant) -> Self {
        Self {
            since: now,
            reports: 0,
            writing: Duration::ZERO,
            longest: Duration::ZERO,
            frames: 0,
            unchanged: 0,
            waiting: Duration::ZERO,
        }
    }

    /// A frame came: whether it sent anything, and how long it waited.
    fn frame(&mut self, sent: bool, waited: Duration) {
        self.frames += 1;
        if !sent {
            self.unchanged += 1;
        }
        self.waiting += waited;
    }

    fn wrote(&mut self, took: Duration) {
        self.reports += 1;
        self.writing += took;
        self.longest = self.longest.max(took);
    }

    /// The log line when one is due, and a fresh count.
    fn due(&mut self, now: Instant, groups: usize) -> Option<String> {
        let over = now.saturating_duration_since(self.since);
        if over < STATS_EVERY {
            return None;
        }
        let secs = over.as_secs_f64();
        let line = format!(
            "{:.1} reports a second over {secs:.0} s ({:.1} per group, {groups} groups), \
             writes {:.1} ms on average, {:.1} ms at most; {} frames came, {} of them \
             unchanged on the device; {:.0} ms waiting for the 40 ms gap ({:.1} ms a frame)",
            f64::from(self.reports) / secs,
            f64::from(self.reports) / secs / groups.max(1) as f64,
            self.writing.as_secs_f64() * 1000.0 / f64::from(self.reports.max(1)),
            self.longest.as_secs_f64() * 1000.0,
            self.frames,
            self.unchanged,
            self.waiting.as_secs_f64() * 1000.0,
            self.waiting.as_secs_f64() * 1000.0 / f64::from(self.frames.max(1)),
        );
        *self = Stats::new(now);
        Some(line)
    }
}

/// "20261027" as "2026-10-27".
fn readable_date(date: &str) -> String {
    if date.len() == 8 && date.is_ascii() {
        format!("{}-{}-{}", &date[..4], &date[4..6], &date[6..])
    } else {
        date.to_string()
    }
}

/// The device behind its allow-list. [`Port::send`] is the only place in this
/// driver that writes to the device, and the gate checks every report right before
/// it goes out.
struct Port<I> {
    io: I,
    gate: Gate,
}

impl<I: HidIo> Port<I> {
    /// Sends `report`, as long as the gate's length says (38 bytes, or 37 for the
    /// test of question 5), if the allow-list lets it out.
    fn send(&mut self, report: &Report) -> DeviceResult<()> {
        let report = &report[..self.gate.length()];
        self.gate.check(report).map_err(DeviceError::Protocol)?;
        self.io.send_feature_report(report).map_err(classify)
    }
}

/// An LED report for `group` with `slots` (slot 1 first; 0x00 leaves an LED).
fn led_report(group: u8, slots: &[u8]) -> Report {
    let mut r = [0; LEN];
    r[0] = REPORT_ID;
    r[1] = group;
    r[FIRST_SLOT..FIRST_SLOT + slots.len()].copy_from_slice(slots);
    r[LEN - 1] = END;
    r
}

/// The hand-back: back to the colours the profile stores (section 6).
fn hand_back() -> Report {
    led_report(GROUP_HAND_BACK, &[])
}

/// One channel's level, 0 to 3: the nearest of off, about 25 %, 50 % and 100 %
/// (section 5; VIRPIL's manual says thirds, two sources measured quarters and
/// halves, which Candela goes by).
fn level(v: u8) -> u8 {
    match v {
        0..=31 => 0,
        32..=95 => 1,
        96..=191 => 2,
        _ => 3,
    }
}

/// A colour byte: 0x80 + R + 4·G + 16·B (section 5). Off is 0x80, never 0x00.
fn encode(c: Rgb) -> u8 {
    0x80 | level(c.r) | level(c.g) << 2 | level(c.b) << 4
}

/// The most light a device may be asked for, all its groups together (a chained
/// panel draws from the same USB port), in quarters of a channel at full (level 1 counts 1, level 2 counts 2, level 3 counts 4): 17 LEDs at level 2 on
/// all three channels, which a Control Panel #2 took, while 13 to 14 of its LEDs
/// at full white (156 and more) restarted it (section 8, "Power limit").
const POWER_BUDGET: u32 = 17 * 3 * 2;

/// What a colour byte's three levels add up to, in [`POWER_BUDGET`]'s unit.
fn power(byte: u8) -> u32 {
    (0..3).map(|ch| [0, 1, 2, 4][usize::from(byte >> (2 * ch) & 3)]).sum()
}

/// The colour bytes of a device's LEDs, the whole of it dimmed evenly, a
/// sixteenth at a time, until it is within [`POWER_BUDGET`]: a frame of many
/// full-white LEDs goes out at half, the look of a darker one is kept.
fn encode_within_budget(colors: &[Rgb]) -> Vec<u8> {
    let mut bytes: Vec<u8> = colors.iter().map(|&c| encode(c)).collect();
    let mut sixteenths = 16u16;
    while sixteenths > 0 && bytes.iter().map(|&b| power(b)).sum::<u32>() > POWER_BUDGET {
        sixteenths -= 1;
        bytes = colors.iter().map(|&c| encode(dimmed(c, sixteenths))).collect();
    }
    bytes
}

fn dimmed(c: Rgb, sixteenths: u16) -> Rgb {
    let dim = |v: u8| (u16::from(v) * sixteenths / 16) as u8;
    Rgb::new(dim(c.r), dim(c.g), dim(c.b))
}

/// The grip's colour in group 0x65 with a panel of `leds` LEDs on the OUT/AUX port:
/// newer firmware shows it on all of them (section 4), so it is dimmed until the
/// panel as a whole is within [`POWER_BUDGET`] (17 LEDs: white at level 2).
fn painted_within_budget(c: Rgb, leds: usize) -> Rgb {
    (0..=16u16)
        .rev()
        .map(|sixteenths| dimmed(c, sixteenths))
        .find(|&c| power(encode(c)) * leds as u32 <= POWER_BUDGET)
        .unwrap_or(Rgb::new(0, 0, 0))
}

/// What `open` knows besides the handle.
struct Meta {
    id: String,
    location: String,
    pid: u16,
    manufacturer: String,
    product: String,
    serial: Option<String>,
}

/// A VPC device's LED collection.
struct Vpc<I: HidIo + 'static> {
    /// Shared with the rate test's thread, which writes through it too.
    port: Arc<Mutex<Port<I>>>,
    info: DeviceInfo,
    timing: Timing,
    clock: Arc<dyn Clock>,
    hand: Option<Hand>,
    /// Which meaning of byte 1 its firmware date stands for (section 4).
    firmware: Firmware,
    /// What its strings or id say it is, and how sure that is.
    detected: Model,
    certainty: Certainty,
    /// The layout in use: the detected one unless the user picked another.
    model: Model,
    chained: Panel,
    grip: bool,
    /// The group a one-LED grip's slot 1 goes in: 0x65, or 0x67 (question 17).
    grip_command: u8,
    /// Reports of 37 bytes, without the F0 (questions 5 and 6 c).
    short: bool,
    /// The rate test, while it runs, and its choice in [`RATE_TESTS`].
    test: Option<RateTest>,
    test_choice: usize,
    /// The group a grip of several LEDs is tried in, and the one it starts in.
    grip_group: u8,
    first_grip_group: u8,
    rate: f64,
    stats: Stats,
    lanes: Vec<Lane>,
    zones: Vec<ZoneInfo>,
    /// The colour byte each slot of each lane last got; `None`: unknown, sent
    /// with the next frame.
    shown: Vec<Vec<Option<u8>>>,
    /// When each lane's last report went out (section 8's 40 ms).
    last_sent: Vec<Option<Instant>>,
    /// Started, and not stopped since.
    started: bool,
    /// Failed writes in a row, and when the next try may go out.
    failures: u32,
    hold_until: Option<Instant>,
    /// Given up after too many failures: nothing more goes out.
    closed: bool,
}

impl<I: HidIo + 'static> Vpc<I> {
    /// Recognises the device from its strings (section 7, "open"). Nothing is sent.
    fn new(io: I, meta: Meta, timing: Timing) -> Result<Self, String> {
        Self::with_clock(io, meta, timing, Arc::new(SystemClock))
    }

    fn with_clock(
        io: I,
        meta: Meta,
        timing: Timing,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, String> {
        let name = layout::product_name(&meta.product);
        let date = layout::firmware_date(&[&meta.manufacturer, &meta.product]);
        let firmware = Firmware::of(date.as_deref());
        let (detected, certainty) = match layout::recognise(&name, meta.pid, firmware) {
            Recognised::Lit(model, certainty) => (model, certainty),
            Recognised::Pedals => {
                return Err(format!(
                    "{}: VPC pedals have no LEDs Candela knows of",
                    if name.is_empty() { "3344" } else { &name }
                ));
            }
        };
        let info = DeviceInfo {
            id: meta.id,
            name: if name.is_empty() {
                format!("VIRPIL {}", detected.label())
            } else {
                format!("VIRPIL {name}")
            },
            vendor: "VIRPIL Controls".into(),
            kind: DeviceKind::Controller,
            driver: DRIVER.into(),
            location: meta.location,
            serial: meta.serial,
            firmware: date,
            product: None,
        };
        let first_grip_group = layout::first_grip_group(&name, firmware);
        let now = clock.now();
        let mut dev = Self {
            port: Arc::new(Mutex::new(Port {
                io,
                gate: Gate::new(&[], false, firmware),
            })),
            info,
            timing,
            clock,
            hand: layout::hand(&name),
            firmware,
            detected,
            certainty,
            model: detected,
            chained: Panel::None,
            grip: true,
            grip_command: GROUP_GRIP,
            short: false,
            test: None,
            test_choice: 0,
            grip_group: first_grip_group,
            first_grip_group,
            rate: DEFAULT_RATE,
            stats: Stats::new(now),
            lanes: Vec::new(),
            zones: Vec::new(),
            shown: Vec::new(),
            last_sent: Vec::new(),
            started: false,
            failures: 0,
            hold_until: None,
            closed: false,
        };
        dev.build_lanes();
        Ok(dev)
    }

    /// The zones of the layout as it is now, and an allow-list for exactly their
    /// groups.
    fn build_lanes(&mut self) {
        self.lanes = layout::lanes(
            self.model,
            self.chained,
            self.grip,
            self.grip_command,
            self.grip_group,
            self.firmware,
        );
        let groups: Vec<u8> = self.lanes.iter().map(|l| l.group).collect();
        let gate = Gate::new(&groups, self.model == Model::Stick, self.firmware);
        lock(&self.port).gate = if self.short { gate.without_end() } else { gate };
        self.zones = self.lanes.iter().map(|l| l.zone.clone()).collect();
        self.shown = self.lanes.iter().map(|l| vec![None; l.slots()]).collect();
        self.last_sent = vec![None; self.lanes.len()];
    }

    /// The layout changed: while running, the device gets its own colours back
    /// first, so no LED keeps a colour of a zone that is gone; the next frame sends
    /// the new zones whole.
    fn relayout(&mut self) -> DeviceResult<()> {
        self.end_test();
        let result = if self.started && !self.closed {
            self.send(&hand_back())
        } else {
            Ok(())
        };
        self.build_lanes();
        result
    }

    /// Sends one report, keeping count of failures (section 8).
    fn send(&mut self, report: &Report) -> DeviceResult<()> {
        if self.closed {
            return Err(not_answering());
        }
        let started = self.clock.now();
        let sent = lock(&self.port).send(report);
        if sent.is_ok() {
            let took = self.clock.now().saturating_duration_since(started);
            self.stats.wrote(took);
        }
        match sent {
            Ok(()) => {
                self.failures = 0;
                self.hold_until = None;
                Ok(())
            }
            // Refused by the gate: a bug, not the device.
            Err(e @ DeviceError::Protocol(_)) => Err(e),
            Err(DeviceError::Disconnected) => Err(DeviceError::Disconnected),
            Err(e) => {
                self.failures += 1;
                if self.failures >= MAX_FAILURES {
                    self.closed = true;
                    return Err(not_answering());
                }
                self.hold_until = Some(self.clock.now() + self.timing.retry_after);
                Err(e)
            }
        }
    }

    /// Section 7, "each frame": per lane, the slots whose colour byte changed, in
    /// one report, the frame's own colours, so the newest always go out.
    ///
    /// Section 8's 40 ms between two reports of a group count from the start of
    /// one write to the start of the next, and a frame that comes sooner waits
    /// out the rest (never more than 40 ms) instead of being held for the next
    /// frame. The service paces frames at the user's rate start to start too, a
    /// hair early at times, so at 25 a second the wait is a millisecond or two.
    /// Counting the gap from the end of a write and holding early frames, as this
    /// driver first did, held back nearly every frame at 25 a second: each group
    /// got every second frame, 12.5 reports a second, and a motion's last colours
    /// waited for the service's resend half a second later.
    ///
    /// The frame's colours are dimmed as a whole when they add up to more light
    /// than section 8's power limit allows ([`encode_within_budget`]), and a grip's
    /// in group 0x65 when a chained panel may show it too
    /// ([`painted_within_budget`]): after such a report the panel's slots are
    /// unknown and go out again.
    ///
    /// While the rate test runs, its lane's colours wait for its end (the test
    /// puts them on the LED then); the other lanes go on as usual.
    fn send_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let paints = self.lanes.len() > 1 && self.lanes[0].group == GROUP_GRIP;
        // Section 8's power limit: many LEDs at full restart a panel.
        let mut bytes = if paints {
            let mut colors = colors.to_vec();
            colors[0] = painted_within_budget(colors[0], colors.len() - 1);
            encode_within_budget(&colors)
        } else {
            encode_within_budget(colors)
        };
        let mut sent = false;
        let mut waited = Duration::ZERO;
        let testing = self.test.as_ref().map(|t| (t.lane, Arc::clone(&t.shared)));
        for k in 0..self.lanes.len() {
            let rest = bytes.split_off(self.lanes[k].slots());
            let want = std::mem::replace(&mut bytes, rest);
            if let Some((_, shared)) = testing.as_ref().filter(|(lane, _)| *lane == k) {
                lock(shared).wanted = want.into_iter().map(Some).collect();
                continue;
            }
            let slots: Vec<u8> = want
                .iter()
                .zip(&self.shown[k])
                .map(|(&w, &s)| if s == Some(w) { 0 } else { w })
                .collect();
            if slots.iter().all(|&b| b == 0) {
                continue;
            }
            if let Some(last) = self.last_sent[k] {
                let wait = (last + self.timing.min_gap).saturating_duration_since(self.clock.now());
                if !wait.is_zero() {
                    self.clock.sleep(wait);
                    waited += wait;
                }
            }
            let report = led_report(self.lanes[k].group, &slots);
            let started = self.clock.now();
            self.send(&report)?;
            sent = true;
            self.last_sent[k] = Some(started);
            self.shown[k] = want.into_iter().map(Some).collect();
            if paints && k == 0 {
                self.shown[1..].iter_mut().flatten().for_each(|s| *s = None);
            }
        }
        self.stats.frame(sent, waited);
        if let Some(line) = self.stats.due(self.clock.now(), self.lanes.len()) {
            tracing::debug!("{}: {line}", self.info.name);
        }
        Ok(())
    }

    fn layout_option(&self) -> DeviceOption {
        let labels = Model::ALL.map(Model::label);
        DeviceOption::choice(
            OPTION_LAYOUT,
            "Layout",
            "Which LEDs the device has. Candela picks it from the device's USB name, \
             which the VPC Configuration Tool can change: if the LEDs don't match, pick \
             the right one, and check it with the LED walk.",
            &labels,
            self.model.label(),
            self.detected.label(),
        )
        .in_group(OPTION_GROUP_LAYOUT)
    }

    fn chained_option(&self) -> DeviceOption {
        let labels = Panel::ALL.map(Panel::label);
        DeviceOption::choice(
            OPTION_CHAINED,
            "Panel on the OUT/AUX port",
            "A control panel plugged into this device's OUT or AUX port is lit through \
             this device. The device can't tell what is plugged in, so pick it here.",
            &labels,
            self.chained.label(),
            Panel::None.label(),
        )
        .in_group(OPTION_GROUP_LAYOUT)
    }

    fn grip_option(&self) -> DeviceOption {
        DeviceOption::boolean(
            OPTION_GRIP,
            "Grip LED",
            "On newer firmware the grip's colour goes to every LED of the device, a \
             panel on its OUT/AUX port included, as long as the grip LED command is \
             group 65. Turn this off if such a panel loses its colours to the grip's.",
            self.grip,
            true,
        )
        .in_group(OPTION_GROUP_LAYOUT)
    }

    fn grip_command_option(&self) -> DeviceOption {
        let labels = GRIP_COMMANDS.map(|(_, l)| l);
        let label = |g: u8| {
            GRIP_COMMANDS
                .iter()
                .find(|(group, _)| *group == g)
                .map_or(GRIP_COMMANDS[0].1, |(_, l)| *l)
        };
        DeviceOption::choice(
            OPTION_GRIP_COMMAND,
            "Grip LED command",
            "Which report lights the one-LED grip. Group 65 lights it on every firmware: \
             older firmware takes it for the grip LED, 2026 firmware for every LED of the \
             device at once, a panel on the OUT/AUX port included. Group 67 is the grip \
             command of VIRPIL's own software on 2026 firmware: it lights the grip only, \
             and may be quicker (not confirmed). On older firmware group 67 is a panel on \
             the OUT/AUX port instead and the grip stays dark: then switch back. While \
             the grip uses group 67, a chained panel isn't lit.",
            &labels,
            label(self.grip_command),
            GRIP_COMMANDS[0].1,
        )
        .in_group(OPTION_GROUP_LAYOUT)
    }

    fn report_length_option(&self) -> DeviceOption {
        DeviceOption::choice(
            OPTION_REPORT_LENGTH,
            "Report length",
            "38 bytes is what VIRPIL's LED tool was seen sending. VIRPIL's own \
             description of the report and a read-back on 2026 firmware give 37, \
             without the end marker: try it if the colours don't change on Linux, or to \
             see whether the LEDs follow more quickly. On Windows the system pads the \
             report to the length the device declares.",
            &REPORT_LENGTHS,
            REPORT_LENGTHS[usize::from(self.short)],
            REPORT_LENGTHS[0],
        )
        .in_group(OPTION_GROUP_OUTPUT)
    }

    fn rate_test_option(&self) -> DeviceOption {
        let current = if self.test.is_some() { self.test_choice } else { 0 };
        DeviceOption::choice(
            OPTION_RATE_TEST,
            "Rate test",
            "Blinks the grip's LEDs on a stick base (else the first LED group) white \
             and off. \"All rates\" goes through 5, 10, 12.5, 16.7, 20 and 25 updates a \
             second, three seconds each, then gives the LEDs their colours back. \"Hold\" \
             blinks at one rate until you pick another or Off: switch between two, say \
             10 and 25, and see whether the blinking looks any different. If it \
             doesn't, the device shows no more than the lower rate, and Updates a \
             second can be set to it. Candela's log names each rate with the reports \
             sent and the write times. Runs only while Candela drives the device.",
            &RATE_TESTS,
            RATE_TESTS[current],
            RATE_TESTS[0],
        )
        .in_group(OPTION_GROUP_OUTPUT)
    }

    /// Starts the rate test ([`rate_test`]) on every slot of the first lane, as
    /// choice `choice` of [`RATE_TESTS`] (not 0), if the device is running: set
    /// before the start, as saved options are, it does nothing.
    fn start_test(&mut self, choice: usize) -> DeviceResult<()> {
        if !self.started || self.test.is_some() {
            return Ok(());
        }
        if self.closed {
            return Err(not_answering());
        }
        let Some(lane) = self.lanes.first() else {
            return Err(DeviceError::Unsupported(
                "the rate test needs an LED: turn the grip LED on, or pick a layout".into(),
            ));
        };
        // Section 8's power limit: on newer firmware 0x65 paints every LED, a
        // chained panel's too, and many full-white LEDs restart a panel.
        if lane.group == GROUP_GRIP && self.chained != Panel::None {
            return Err(DeviceError::Unsupported(
                "the rate test doesn't blink group 65 with a panel on the OUT/AUX port: on \
                 newer firmware it would light every LED full white. Pick group 67 as the \
                 grip LED command, or no panel, for the test."
                    .into(),
            ));
        }
        let plan = Plan {
            name: self.info.name.clone(),
            lane: 0,
            group: lane.group,
            before: self.shown[0].clone(),
            last_sent: self.last_sent[0],
            min_gap: self.timing.min_gap,
            steps: match choice {
                1 => rate_test::STEPS.to_vec(),
                c => vec![rate_test::STEPS[c - 2]],
            },
            hold: choice >= 2,
        };
        self.test_choice = choice;
        self.test = Some(RateTest::start(
            Arc::clone(&self.port),
            Arc::clone(&self.clock),
            plan,
        )?);
        Ok(())
    }

    /// Takes over how the rate test left its lane, once it is over by itself.
    fn settle_test(&mut self) {
        if self.test.as_ref().is_some_and(RateTest::is_over) {
            self.end_test();
        }
    }

    /// Ends the rate test, if it runs (its LED gets its colour back), and takes
    /// over how it left its lane.
    fn end_test(&mut self) {
        if let Some(test) = self.test.take() {
            let lane = test.lane;
            let ended = test.finish();
            self.test_ended(lane, ended);
        }
    }

    fn test_ended(&mut self, lane: usize, ended: Option<Ended>) {
        let Some(ended) = ended else {
            // Gone wrong: what the lane shows isn't known.
            if let Some(s) = self.shown.get_mut(lane) {
                s.iter_mut().for_each(|b| *b = None);
            }
            return;
        };
        if ended.handed_back {
            self.forget_shown();
        }
        if let Some(s) = self.shown.get_mut(lane).filter(|s| s.len() == ended.shown.len()) {
            *s = ended.shown;
        }
        if let Some(at) = ended.last_sent
            && let Some(last) = self.last_sent.get_mut(lane)
        {
            *last = Some(last.map_or(at, |l| l.max(at)));
        }
    }

    fn grip_group_option(&self) -> DeviceOption {
        let labels = GRIP_GROUPS.map(|(_, l)| l);
        let label = |g: u8| {
            GRIP_GROUPS
                .iter()
                .find(|(group, _)| *group == g)
                .map_or(GRIP_GROUPS[0].1, |(_, l)| *l)
        };
        DeviceOption::choice(
            OPTION_GRIP_GROUP,
            "Grip LED group",
            "Where a grip's LEDs are depends on the firmware and on how the grip is set \
             up in the VPC Configuration Tool, which Candela can't read. If the LED walk \
             lights nothing in group 67, try group 68.",
            &labels,
            label(self.grip_group),
            label(self.first_grip_group),
        )
        .in_group(OPTION_GROUP_LAYOUT)
    }

    /// The firmware date and the meaning of the LED groups Candela takes it for
    /// (sections 2.2 and 4).
    fn firmware_note(&self) -> String {
        let newer = readable_date(layout::NEWER_FROM);
        match (self.firmware, self.info.firmware.as_deref()) {
            (Firmware::Newer, Some(date)) => format!(
                "Firmware {} (from its USB name): Candela takes it for firmware from {newer} \
                 on, whose LED groups are 65 for every LED at once and 67 and 68 for slave \
                 boards 1 and 2 (a grip of several LEDs is one of them).",
                readable_date(date)
            ),
            (Firmware::Older, Some(date)) => format!(
                "Firmware {} (from its USB name): Candela takes it for firmware before \
                 {newer}, whose LED groups are 65 for a one-LED grip and 68 for the Alpha \
                 Prime's extended LEDs. Firmware from 2026 may already use the newer \
                 groups (67 and 68 for slave boards, a grip of several LEDs being one).",
                readable_date(date)
            ),
            _ => "No firmware date in its USB name: Candela can't tell which LED groups the \
                  firmware uses, and takes it for older firmware."
                .to_string(),
        }
    }

    fn rate_option(&self) -> DeviceOption {
        DeviceOption::number(
            OPTION_RATE,
            "Updates per second",
            "How often Candela may send new colours: at most one report per LED group \
             every 40 ms, 25 a second, which is known to work. Fewer is gentler on the \
             device. If the rate test shows the LEDs following only up to 10, 12.5 or \
             16.7 a second, set that here. The device has only 64 colours (four levels \
             per colour), so fades go in visible steps at any rate: a higher rate \
             doesn't make them smoother.",
            (1.0, MAX_RATE, RATE_STEP),
            "",
            self.rate,
            DEFAULT_RATE,
        )
        .in_group(OPTION_GROUP_OUTPUT)
    }
}

fn not_answering() -> DeviceError {
    DeviceError::NotAnswering(
        "The VPC device stopped taking colours. If the VPC Configuration Tool just saved \
         it, it restarts by itself; otherwise unplug it and plug it in again."
            .into(),
    )
}

impl<I: HidIo + 'static> Device for Vpc<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities::live(self.rate as f32).with_note(
            "Only 64 colours, a limit of the device: VIRPIL's LEDs take four levels per \
             colour (off, about 25 %, 50 % and 100 %), and VIRPIL's own software is held \
             to the same 64. Candela shows the nearest of them. Fades and slow colour \
             changes therefore go in a few visible steps, which can look like lag at any \
             update rate; effects of clearly different colours, flashes and solid \
             colours look best. Only changed LEDs are sent.",
        );
        caps = caps.with_note(self.firmware_note());
        match self.model {
            Model::Stick => {
                caps = caps.with_note(format!(
                    "Shown as a grip with one LED (group {:02X}, slot 1). If the grip has \
                     several LEDs and they all show one colour, or it doesn't light at all: \
                     {GRIP_STEPS}",
                    self.grip_command
                ));
                if self.grip_command == GROUP_BOARD_1 {
                    caps = caps.with_note(
                        "The grip LED command is group 67, the grip command of 2026 \
                         firmware (a test). On older firmware that group is a panel on the \
                         OUT/AUX port and the grip stays dark: then pick group 65 again.",
                    );
                }
            }
            Model::GripLeds => {
                caps = caps.with_note(format!(
                    "The grip's LEDs are listed by slot: nobody has published which slot \
                     is which LED or how many there are, and Candela can't read the grip's \
                     setup from the device. {GRIP_STEPS} If the grip has a single LED, \
                     pick the one-LED grip layout instead."
                ))
            }
            _ => {}
        }
        if self.model == self.detected {
            match self.certainty {
                Certainty::Known => {}
                Certainty::Guessed(note) => caps = caps.with_note(note),
                Certainty::Unknown => {
                    caps = caps.with_note(
                        "Candela doesn't know this model's LEDs: it shows the on-board \
                         LEDs 1 to 20. Pick its layout in LED layout, or find its LEDs \
                         with the LED walk.",
                    )
                }
            }
        }
        if self.short {
            caps = caps.with_note(
                "Reports go out as 37 bytes, without the end marker (a test). If the \
                 colours stop changing, pick 38 bytes again.",
            );
        }
        if layout::chained_conflict(
            self.model,
            self.chained,
            self.grip,
            self.grip_command,
            self.grip_group,
        ) {
            caps = caps.with_note(
                "The chained panel isn't lit while the grip's LEDs are tried in group 67, \
                 which the panel uses too.",
            );
        }
        match self.hand {
            Some(Hand::Left) => caps = caps.with_note("Left-hand device (by its USB name)."),
            Some(Hand::Right) => caps = caps.with_note("Right-hand device (by its USB name)."),
            None => {}
        }
        caps.with_note(
            "Nothing is saved on the device: when Candela stops, it shows the colours of \
             its profile again. Close the VPC Configuration Tool (never save a profile \
             while Candela runs) and other LED tools (VPC LED Control, ViLA, \
             CockpitLink, SPAD.neXt or Joystick Gremlin LED plugins, FSUIPC LED scripts, \
             LightFeedback): the last program to send wins. LEDs the profile lights on \
             a button press or shift may override Candela's colours.",
        )
    }

    fn start(&mut self) -> DeviceResult<()> {
        // No take-over message: the first report changes the LEDs (section 7).
        if self.closed {
            return Err(not_answering());
        }
        self.started = true;
        self.forget_shown();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let expected = self.total_leds();
        if colors.len() != expected {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {expected}",
                colors.len()
            )));
        }
        if !self.started {
            return Err(DeviceError::Protocol("the lighting isn't started".into()));
        }
        if self.closed {
            return Err(not_answering());
        }
        self.settle_test();
        // Waiting after a failure: the changes stay pending (section 8).
        if self.hold_until.is_some_and(|t| self.clock.now() < t) {
            return Ok(());
        }
        self.send_frame(colors)
    }

    /// Nothing is read back, and nothing tells when another program changed a
    /// colour (section 12): a still frame goes out once more, a moment after the
    /// last change, and then not again.
    fn resend(&self) -> Resend {
        Resend {
            first: Resend::DEFAULT.first,
            every: None,
        }
    }

    fn forget_shown(&mut self) {
        for s in &mut self.shown {
            s.iter_mut().for_each(|b| *b = None);
        }
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut options = vec![self.layout_option(), self.chained_option()];
        match self.model {
            Model::Stick => {
                options.push(self.grip_option());
                options.push(self.grip_command_option());
            }
            Model::GripLeds => options.push(self.grip_group_option()),
            _ => {}
        }
        options.push(self.rate_option());
        options.push(self.report_length_option());
        options.push(self.rate_test_option());
        options
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let invalid = || DeviceError::Unsupported(format!("invalid value {value} for {key}"));
        self.settle_test();
        match key {
            OPTION_LAYOUT => {
                // The old name of the grip of several LEDs, as saved before.
                let renamed = (value.as_str() == Some(layout::OLD_PRIME_LABEL))
                    .then(|| serde_json::Value::from(Model::GripLeds.label()));
                let v = self.layout_option().check(renamed.as_ref().unwrap_or(value))?;
                let model = Model::from_label(v.as_str().unwrap_or_default()).ok_or_else(invalid)?;
                if model != self.model {
                    self.model = model;
                    return self.relayout();
                }
            }
            OPTION_CHAINED => {
                let v = self.chained_option().check(value)?;
                let panel = Panel::from_label(v.as_str().unwrap_or_default()).ok_or_else(invalid)?;
                if panel != self.chained {
                    self.chained = panel;
                    return self.relayout();
                }
            }
            // Kept whatever the layout, so saved choices come back in any order.
            OPTION_GRIP => {
                let on = self.grip_option().check(value)?.as_bool().ok_or_else(invalid)?;
                if on != self.grip {
                    self.grip = on;
                    return self.relayout();
                }
            }
            // Kept whatever the layout too; the names of earlier versions still count.
            OPTION_GRIP_GROUP => {
                let label = value.as_str().ok_or_else(invalid)?;
                let group = GRIP_GROUPS
                    .iter()
                    .chain(&OLD_GRIP_GROUPS)
                    .find(|(_, l)| *l == label)
                    .map(|(g, _)| *g)
                    .ok_or_else(invalid)?;
                if group != self.grip_group {
                    self.grip_group = group;
                    return self.relayout();
                }
            }
            OPTION_RATE => {
                self.rate = self.rate_option().check(value)?.as_f64().ok_or_else(invalid)?;
            }
            // Kept whatever the layout, like the grip's other choices.
            OPTION_GRIP_COMMAND => {
                let v = self.grip_command_option().check(value)?;
                let group = GRIP_COMMANDS
                    .iter()
                    .find(|(_, l)| Some(*l) == v.as_str())
                    .map(|(g, _)| *g)
                    .ok_or_else(invalid)?;
                if group != self.grip_command {
                    self.grip_command = group;
                    return self.relayout();
                }
            }
            OPTION_REPORT_LENGTH => {
                let v = self.report_length_option().check(value)?;
                let short = v.as_str() == Some(REPORT_LENGTHS[1]);
                if short != self.short {
                    self.end_test();
                    self.short = short;
                    // The gate takes the new length; the next frame sends it all.
                    self.build_lanes();
                }
            }
            OPTION_RATE_TEST => {
                // Earlier versions saved a switch: on is every rate in turn.
                let choice = match value.as_bool() {
                    Some(on) => usize::from(on),
                    None => {
                        let v = self.rate_test_option().check(value)?;
                        RATE_TESTS
                            .iter()
                            .position(|l| Some(*l) == v.as_str())
                            .ok_or_else(invalid)?
                    }
                };
                // Another choice ends the one running (its LEDs get their colours
                // back) before it starts.
                self.end_test();
                if choice > 0 {
                    return self.start_test(choice);
                }
            }
            _ => return Err(DeviceError::Unsupported(format!("no option {key}"))),
        }
        Ok(())
    }

    /// Section 7, "stop": the hand-back, once, so the device shows its profile's
    /// colours again.
    fn stop(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        self.end_test();
        self.started = false;
        self.forget_shown();
        if self.closed {
            return Ok(());
        }
        self.send(&hand_back())
    }
}

/// A device dropped while running (the service ending without a stop) gets its
/// colours back too.
impl<I: HidIo + 'static> Drop for Vpc<I> {
    fn drop(&mut self) {
        if self.started {
            let _ = self.stop();
        }
    }
}

/// Behind [`SUPPORTED`], once more: only vendor 0x3344's LED collection (section
/// 2.1), whatever entry or device rule matched. Atmel's id of very old firmware
/// (0x03EB) isn't opened (section 1).
fn admit(vid: u16, usage_page: u16, usage: u16) -> Result<(), String> {
    if vid != layout::VIRPIL {
        return Err(format!("vendor {vid:04x} isn't VIRPIL's 3344"));
    }
    if (usage_page, usage) != (layout::PAGE_VENDOR, layout::USAGE_LEDS) {
        return Err(format!(
            "collection {usage_page:04X}:{usage:04X} isn't VPC's LED collection FF00:0001"
        ));
    }
    Ok(())
}

/// The device's id: from its serial string, without the product id, which changes
/// with a firmware update or a new profile (section 2.1); where it has no serial,
/// the usual id.
fn device_id(info: &hidapi::DeviceInfo) -> String {
    match info.serial_number().map(str::trim).filter(|s| !s.is_empty()) {
        Some(serial) => hid_util::sanitize_id(&format!("{DRIVER}:3344:{serial}")),
        None => hid_util::device_id(DRIVER, info),
    }
}

/// Opens one matched LED collection. Nothing is sent until the first frame.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    _entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    admit(info.vendor_id(), info.usage_page(), info.usage())?;
    let text = |s: Option<&str>| s.map(str::trim).unwrap_or_default().to_string();
    let meta = Meta {
        id: device_id(info),
        location: info.path().to_string_lossy().into_owned(),
        pid: info.product_id(),
        manufacturer: text(info.manufacturer_string()),
        product: text(info.product_string()),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
    };
    // Recognised before the device is opened: pedals aren't (whatever the firmware).
    let name = layout::product_name(&meta.product);
    if let Recognised::Pedals = layout::recognise(&name, meta.pid, Firmware::Unknown) {
        return Err("VPC pedals have no LEDs Candela knows of".into());
    }
    let io = hid_util::open_device(api, info)?;
    Ok(Box::new(Vpc::new(io, meta, Timing::REAL)?))
}

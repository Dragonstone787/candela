//! The ARCTIC Fan Controller (`3904:f001`): the duty and speed of its ten channels.
//! It has no lighting.
//!
//! **Experimental**, untested on real hardware. Built from the clean-room
//! description [`docs/protocols/arctic.md`](../../../../docs/protocols/arctic.md)
//! alone (the section numbers below are that file's) and Candela's own code.
//!
//! # Protocol
//!
//! Three HID reports ([`wire`]): the controller sends every channel's duty and
//! speed about once a second without being asked (input 01); one output report 01
//! sets all ten duties at once; the controller accepts or refuses it (input 02),
//! which takes up to 563 ms. Nothing is stored: after a power loss every channel
//! runs at 40 %.
//!
//! # One report for all
//!
//! Every write carries all ten channels, so the ones Candela doesn't run get the
//! duty of the controller's newest reading, unchanged, and without a reading
//! younger than 3 s nothing is written at all. The changes of all channels go out
//! together, at most once a second ([`FanController::flush`], run after fan control
//! has said what it wants), and only when something changed. A refusal or silence
//! gets one more try. As a confirmation doesn't say which write it is for, the
//! readings decide: when they still show another duty a while later, it is sent
//! again.
//!
//! # Handing back, sleep and crashes
//!
//! The controller has no control of its own: it keeps the last duty. When Candela
//! lets go of its channels, their exit speeds go out in one last report. After a
//! sleep the driver waits for a fresh reading before it sends anything. A crash
//! leaves the fans where they were, so a channel never gets less than
//! [`FAN_LOWEST`] %, and one the user marked as a pump never less than
//! [`PUMP_FLOOR`] %; stopping a fan isn't offered.
//!
//! # Left alone
//!
//! - Any other report ([`wire::allowed`], asked right before the only write).
//! - On Linux a controller the kernel's own driver has ([`crate::device_nodes`]).
//!   Candela only reads it there, and the user is told what that driver does
//!   ([`KERNEL_NOTE`], question 6): its duties are its own memory, and a write
//!   through it sets the other nine channels too.
//! - While ARCTIC's own program runs the service sends no duties here (section 12).
//! - ARCTIC's RGB Controller (`1a86:7523`): its USB id is that of a serial chip in
//!   thousands of other products, so Candela never sends anything to it.

mod wire;

#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::device_nodes::{self, Node, report_len};
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo, classify};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    FanChannel, FanReading, FanSet, OPTION_GROUP_LAYOUT, OutputMode, Resend, Rgb, SleepLighting,
    ZoneInfo,
};
use hidapi::HidApi;
use std::time::{Duration, Instant};
use wire::{CHANNELS, Duties, LEN, Said};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "arctic_fan_controller";

const VID: u16 = 0x3904;
const PID: u16 = 0xF001;

pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "ARCTIC",
    name: "Fan Controller",
    vid: VID,
    pid: Some(PID),
    interface: None,
    usage_page: None,
    usage: None,
    collection: None,
    experimental: true,
}];

/// The lowest duty of a fan: Candela's usual one on fan controllers.
const FAN_LOWEST: u8 = 20;
/// The lowest duty of a channel marked as a pump.
const PUMP_FLOOR: u8 = 50;

/// Reports taken in one go, at most.
const DRAIN_MAX: usize = 128;

const FAN: &str = "Fan";
const PUMP: &str = "Pump";
const OPTION_HELP: &str = "The controller can't tell a pump from a fan. A pump never gets less \
    than 50 %, a fan never less than 20 %.";
const NOTE: &str = "Untested. Nothing is stored on the controller: it keeps the last speed while \
    it has power, and starts at 40 %. Mark a channel with a pump on it as one. Close ARCTIC's own \
    program: while it runs, Candela leaves the fans to it.";

/// Added to why a controller Linux's own driver has isn't opened (section 1,
/// question 6): Candela writes nothing through that driver, but the user should know
/// before a channel is set through it.
const KERNEL_NOTE: &str = "The speed settings it shows are what it last sent: 40 % for every \
    channel after it was loaded, not what the controller runs. A speed set through it for one \
    channel also sends 40 % to every channel it hasn't set since it was loaded, a pump's too: \
    set a pump's channel first.";

/// Why the controller at a node the kernel's driver has isn't opened, as the user
/// is told it.
fn kernel_refusal(why: &str) -> String {
    format!("{why}. {KERNEL_NOTE}")
}

/// The waits of sections 7 and 8.
#[derive(Clone, Copy)]
struct Timing {
    /// For the first reading at the opening and after a sleep.
    first: Duration,
    /// For the controller's word on a write.
    verdict: Duration,
    /// Between two writes.
    pace: Duration,
    /// Readings older than this count for nothing.
    stale: Duration,
    /// So long after a write the readings must show it.
    recheck: Duration,
    /// A reading that comes within this time of a write was made before it.
    settled: Duration,
}

impl Timing {
    const REAL: Self = Self {
        first: Duration::from_secs(2),
        verdict: Duration::from_secs(1),
        // One a second; a little less, as fan control calls about that often.
        pace: Duration::from_millis(950),
        stale: Duration::from_secs(3),
        recheck: Duration::from_secs(5),
        settled: Duration::from_millis(100),
    };
}

/// Who runs a channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Slot {
    /// Not Candela: it keeps the duty it has.
    #[default]
    Free,
    Managed(u8),
    /// Candela lets go of it once the controller has this duty.
    Leaving(u8),
}

impl Slot {
    fn wants(self) -> Option<u8> {
        match self {
            Slot::Free => None,
            Slot::Managed(d) | Slot::Leaving(d) => Some(d),
        }
    }
}

fn channel_id(channel: usize) -> String {
    format!("channel{}", channel + 1)
}

fn channel_name(channel: usize) -> String {
    format!("Channel {}", channel + 1)
}

fn option_key(channel: usize) -> String {
    format!("{}_drives", channel_id(channel))
}

struct FanController<I> {
    io: I,
    info: DeviceInfo,
    timing: Timing,
    /// The newest reading, and when it came.
    now: Option<(Duties, [u16; CHANNELS], Instant)>,
    slots: [Slot; CHANNELS],
    pump: [bool; CHANNELS],
    /// Channels whose fan was seen turning.
    turned: [bool; CHANNELS],
    /// The duties the controller last accepted from Candela, and when.
    accepted: Option<(Duties, Instant)>,
    wrote: Option<Instant>,
    /// Nobody knows whether the last write came through: the controller hasn't said so,
    /// and there was no reading since.
    unclear: bool,
    /// Fan control said something since the last flush. While it is silent (it
    /// leaves the fans to ARCTIC's program) nothing goes out, whatever the readings
    /// show, and what it wanted before is forgotten.
    asked: bool,
    /// Why the last flush failed: told to the service with its next command, or before
    /// that when the controller is gone ([`Device::keepalive`]).
    failed: Option<DeviceError>,
}

impl<I: HidIo> FanController<I> {
    /// Waits for the first reading: without one it isn't this controller.
    fn connect(io: I, info: DeviceInfo, timing: Timing) -> DeviceResult<Self> {
        let mut d = Self {
            io,
            info,
            timing,
            now: None,
            slots: [Slot::Free; CHANNELS],
            pump: [false; CHANNELS],
            turned: [false; CHANNELS],
            accepted: None,
            wrote: None,
            unclear: false,
            asked: false,
            failed: None,
        };
        d.first_reading()?;
        Ok(d)
    }

    /// Reads one report, waiting at most `wait`; `None` when none came.
    fn read(&mut self, wait: Duration) -> DeviceResult<Option<Option<Said>>> {
        let mut buf = [0u8; 64];
        let n = match self.io.read_timeout(&mut buf, wait.as_millis() as i32) {
            Ok(n) => n,
            Err(DeviceError::Timeout) => return Ok(None),
            Err(e) => return Err(classify(e)),
        };
        let said = wire::parse(&buf[..n]);
        if let Some(Said::Values { duties, rpm }) = said {
            // One made just before the last write still shows the duties before it: a
            // channel Candela let go of would get its old one back with the next write.
            let early = self.wrote.is_some_and(|t| t.elapsed() < self.timing.settled);
            self.unclear &= early;
            let duties = self.now.filter(|_| early).map_or(duties, |(last, ..)| last);
            self.now = Some((duties, rpm, Instant::now()));
            for (turned, r) in self.turned.iter_mut().zip(rpm) {
                *turned |= r > 0;
            }
        }
        Ok(Some(said))
    }

    /// Takes every report that waits: the newest reading stays, old verdicts go.
    fn drain(&mut self) -> DeviceResult<()> {
        for _ in 0..DRAIN_MAX {
            if self.read(Duration::ZERO)?.is_none() {
                break;
            }
        }
        Ok(())
    }

    /// Waits for a reading made from now on.
    fn first_reading(&mut self) -> DeviceResult<()> {
        self.drain()?;
        self.now = None;
        let deadline = Instant::now() + self.timing.first;
        while self.now.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            if self.read(left)?.is_none() || left.is_zero() {
                break;
            }
        }
        match self.now {
            Some(_) => Ok(()),
            None => Err(DeviceError::Timeout),
        }
    }

    /// The newest reading, unless it is stale.
    fn fresh(&self) -> Option<(Duties, [u16; CHANNELS])> {
        let (duties, rpm, at) = self.now?;
        (at.elapsed() < self.timing.stale).then_some((duties, rpm))
    }

    /// The only write, and the controller's word on it: `false` when it refused it
    /// or said nothing.
    fn write(&mut self, duties: &Duties) -> DeviceResult<bool> {
        let report = wire::duties(duties);
        wire::allowed(&report).map_err(DeviceError::Protocol)?;
        // A verdict from before doesn't count for this write.
        self.drain()?;
        // What it accepted before counts no longer, whatever comes of this one.
        (self.accepted, self.unclear) = (None, true);
        self.wrote = Some(Instant::now());
        if let Err(e) = self.io.write(&report) {
            // It may have come through late: nor do the readings that wait count.
            self.wrote = Some(Instant::now());
            let _ = self.drain();
            return Err(classify(e));
        }
        let deadline = Instant::now() + self.timing.verdict;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.read(left)? {
                Some(Some(Said::Accepted)) => {
                    self.unclear = false;
                    return Ok(true);
                }
                Some(Some(Said::Refused)) | None => return Ok(false),
                Some(_) if left.is_zero() => return Ok(false),
                Some(_) => {}
            }
        }
    }

    /// Brings the controller up to what is wanted: nothing, or one report for all
    /// channels. With `now`, without waiting for the pace.
    fn flush(&mut self, now: bool) -> DeviceResult<()> {
        self.drain()?;
        let wants = self.slots.map(Slot::wants);
        if wants.iter().all(Option::is_none) {
            return Ok(());
        }
        let Some((shown, _)) = self.fresh() else {
            // The other channels' duties aren't known, so nothing may go out.
            return Err(DeviceError::Timeout);
        };
        let missing = |(c, want): (usize, u8)| match &self.accepted {
            Some((given, at)) if given[c] == want => {
                shown[c] != want && at.elapsed() >= self.timing.recheck
            }
            _ => shown[c] != want,
        };
        let due = self.unclear
            || wants
                .iter()
                .enumerate()
                .filter_map(|(c, w)| Some((c, (*w)?)))
                .any(missing);
        if due {
            if !now && self.wrote.is_some_and(|t| t.elapsed() < self.timing.pace) {
                return Ok(());
            }
            // Taken anew before each try: the other channels keep their newest duty.
            let mut done = false;
            for _ in 0..2 {
                let mut duties = self.now.map_or(shown, |n| n.0);
                for (d, want) in duties.iter_mut().zip(wants) {
                    *d = want.unwrap_or(*d);
                }
                if self.write(&duties)? {
                    self.accepted = Some((duties, Instant::now()));
                    // Until the next reading: a write before it must not take a
                    // channel Candela just let go of back to its old duty.
                    if let Some(now) = &mut self.now {
                        now.0 = duties;
                    }
                    done = true;
                    break;
                }
            }
            if !done {
                return Err(DeviceError::Io(
                    "the fan controller didn't accept the speeds".into(),
                ));
            }
        }
        for s in &mut self.slots {
            if matches!(s, Slot::Leaving(_)) {
                *s = Slot::Free;
            }
        }
        Ok(())
    }

    fn leaving(&self) -> bool {
        self.slots.iter().any(|s| matches!(s, Slot::Leaving(_)))
    }

    fn lowest(&self, channel: usize) -> u8 {
        if self.pump[channel] {
            PUMP_FLOOR
        } else {
            FAN_LOWEST
        }
    }

    fn channel(channel: &str) -> DeviceResult<usize> {
        (0..CHANNELS)
            .find(|&c| channel_id(c) == channel)
            .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))
    }
}

impl<I: HidIo> Device for FanController<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            output: OutputMode::EffectsOnly,
            // (Nothing is sent for it.)
            keepalive_ms: Some(2000),
            notes: vec![NOTE.to_string()],
        }
    }

    /// Only says when the controller is gone, which a reading found out.
    fn keepalive(&mut self) -> DeviceResult<()> {
        match self.failed.take_if(|e| matches!(e, DeviceError::Disconnected)) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// After a sleep it may have started afresh at 40 %: a new reading first, then
    /// fan control's next commands go out again.
    fn start(&mut self) -> DeviceResult<()> {
        self.slots = [Slot::Free; CHANNELS];
        self.accepted = None;
        self.failed = None;
        self.first_reading()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.is_empty() {
            Ok(())
        } else {
            Err(DeviceError::Protocol(
                "the fan controller has no LEDs".into(),
            ))
        }
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none("Candela drives no lighting on this device.")
    }

    fn options(&self) -> Vec<DeviceOption> {
        (0..CHANNELS)
            .map(|c| {
                DeviceOption::choice(
                    option_key(c),
                    channel_name(c),
                    OPTION_HELP,
                    &[FAN, PUMP],
                    if self.pump[c] { PUMP } else { FAN },
                    FAN,
                )
                .in_group(OPTION_GROUP_LAYOUT)
            })
            .collect()
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let channel = (0..CHANNELS)
            .find(|&c| option_key(c) == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = self.options().swap_remove(channel).check(value)?;
        self.pump[channel] = value.as_str() == Some(PUMP);
        // A pump that runs below its floor now is raised with the next flush.
        let lowest = self.lowest(channel);
        if let Slot::Managed(d) | Slot::Leaving(d) = &mut self.slots[channel] {
            *d = (*d).max(lowest);
            self.asked = true;
        }
        Ok(())
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        (0..CHANNELS)
            .map(|c| {
                let (id, name) = (channel_id(c), channel_name(c));
                if self.pump[c] {
                    FanChannel::pump(id, name, f32::from(PUMP_FLOOR))
                } else {
                    // Whether a fan is plugged in shows only once it turns; one
                    // Candela runs is taken to be there, so that a stall shows.
                    let there = self.turned[c] || self.slots[c] != Slot::Free;
                    FanChannel::fan(id, name, u8::from(there)).with_min_duty(f32::from(FAN_LOWEST))
                }
                .without_hand_back()
                // While the PC restarts, or is off with standby power.
                .kept_without_power()
                // Opened, it has a reading; the duties go out with the readings the
                // rescue takes (`the_emergency_service_rescues_with_one_set`).
                .rescued_by_one_set()
            })
            .collect()
    }

    /// Notes what is wanted; [`FanController::flush`] sends all channels' changes
    /// together, once fan control reads the speeds back or lets go of the last one.
    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let c = Self::channel(channel)?;
        self.asked = true;
        match set {
            FanSet::Duty(d) => {
                let duty = if d.is_nan() {
                    100
                } else {
                    d.round().clamp(f32::from(self.lowest(c)), 100.0) as u8
                };
                self.slots[c] = Slot::Managed(duty);
                self.failed.take().map_or(Ok(()), Err)
            }
            FanSet::Hardware => Err(DeviceError::Unsupported(
                "the controller has no fan control of its own to give a channel back to".into(),
            )),
            FanSet::Release => {
                if let Slot::Managed(d) = self.slots[c] {
                    self.slots[c] = Slot::Leaving(d);
                }
                // The last one: nobody may come by to flush after this.
                if !self.slots.iter().any(|s| matches!(s, Slot::Managed(_))) {
                    return self.flush(true);
                }
                Ok(())
            }
        }
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        let asked = std::mem::take(&mut self.asked);
        if !asked {
            for s in &mut self.slots {
                if matches!(s, Slot::Managed(_)) {
                    *s = Slot::Free;
                }
            }
        }
        let result = if asked || self.leaving() {
            self.flush(false)
        } else {
            self.drain()
        };
        if let Err(e) = result {
            self.failed = Some(e);
        }
        let now = self.fresh();
        (0..CHANNELS)
            .map(|c| {
                FanReading::new(
                    channel_id(c),
                    now.map(|n| u32::from(n.1[c])),
                    now.map(|n| f32::from(n.0[c])),
                )
            })
            .collect()
    }

    /// Exit speeds that are still on their way go out now.
    fn stop(&mut self) -> DeviceResult<()> {
        if self.leaving() {
            return self.flush(true);
        }
        Ok(())
    }
}

/// Section 2: report 01 both ways, 32 bytes with its id, and input report 02.
fn is_the_controllers(node: &Node) -> bool {
    declares(|kind, id| report_len(&node.fields, kind, id))
}

fn declares(len: impl Fn(Kind, u8) -> Option<usize>) -> bool {
    len(Kind::Input, wire::VALUES) == Some(LEN - 1)
        && len(Kind::Output, wire::VALUES) == Some(LEN - 1)
        && len(Kind::Input, wire::VERDICT).is_some()
}

/// Opens the controller and waits for its first reading. No duty is set.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    // By the real ids, also when a device rule matched another device.
    let (vid, pid) = (info.vendor_id(), info.product_id());
    if (vid, pid) != (VID, PID) {
        let why = format!(
            "{vid:04x}:{pid:04x}: this driver opens ARCTIC's fan controller (3904:f001) only"
        );
        return (Err(why), Vec::new());
    }
    let location = info.path().to_string_lossy().into_owned();
    if let Some(why) = device_nodes::kernel_has_it(&location) {
        return (Err(kernel_refusal(&why)), Vec::new());
    }
    let node = device_nodes::nodes(api, info, None)
        .into_iter()
        .find(is_the_controllers);
    let Some(node) = node else {
        let why = "it doesn't have the fan controller's reports, or may not be opened; nothing \
            was sent";
        return (Err(format!("{}: {why}", entry.name)), Vec::new());
    };
    let device_info = DeviceInfo {
        id: hid_util::device_id(DRIVER, info),
        name: "ARCTIC Fan Controller".to_string(),
        vendor: SUPPORTED[0].vendor.to_string(),
        kind: DeviceKind::Fan,
        driver: DRIVER.to_string(),
        location,
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        firmware: None,
        product: None,
    };
    match FanController::connect(node.io, device_info, Timing::REAL) {
        Ok(d) => (Ok(Box::new(d)), Vec::new()),
        Err(e) => {
            let why = format!("{}: no reading from it ({e}); nothing was sent", entry.name);
            (Err(why), Vec::new())
        }
    }
}

//! MSI's MEG and MPG Coreliquid coolers (S360, S280, X360, X240, D360, D240, K360 and
//! K240): speeds, duties and the liquid's temperature, and the pump and fans of the S,
//! X and K360 coolers. The other coolers' screens are USB devices of their own, which
//! this driver never opens (candela-lcd's `msi_coreliquid_lcd` has some of them).
//!
//! **Experimental.** Nobody has run it on a device yet. Built from the written
//! description in
//! [`docs/protocols/msi-coreliquid.md`](../../../../docs/protocols/msi-coreliquid.md)
//! and Candela's own code alone: what its sections 0 and 0.1 decided, which override
//! the rest.
//!
//! The protocol in short: HID reports with id `D0`, 64 bytes ([`wire`]). The status
//! is asked for once a second. The setup is five blocks, one per fan or pump, in
//! two messages 60 ms apart: duties, then temperatures.
//!
//! The quirks:
//!
//! - **Only a cooler that says which model it is is set** ([`Family::fits`]); the
//!   others are only read. So are the D360 and D240 under every id, and a K240: no
//!   public driver sets them (question 21). Their id `3474`, which no public driver
//!   knows, isn't opened. While the question gets no answer at all (a monitoring
//!   program held the lock), it is asked again every [`Timing::rest`].
//! - **A fixed duty at every temperature.** The cooler's curves follow the last
//!   temperature a program fed it, for ever, so they would freeze with a crash.
//!   Candela sends curves that are flat. What a crash leaves behind is a fixed duty:
//!   at least 60 % for the pump, 20 % for a fan.
//! - **A K360 is fed 100 °C once after the state after power-on**, as the public
//!   driver does after a change of mode ([`wire::feed`]); nothing else is fed.
//! - **The K360's ring is left alone**: its feature report never goes out. The one
//!   public driver stores its colours, and Candela's own way nobody tried
//!   (question 28).
//! - A message sets all five. One nobody chose that follows a temperature gets the
//!   duty it runs at now.
//! - **Everything runs at full speed** while the liquid is at 60 °C or more, or while
//!   its temperature is gone or never came. A temperature of fan control that is
//!   critical or gone is for fan control to answer on the channels it runs; the ones
//!   nobody chose get full speed here ([`Source::tell_temperatures`]).
//! - Full speed waits for no answer. **What failed never leaves anything slower than
//!   it was asked to run** ([`outruns`]): it gets the state after power-on, the pump at
//!   100 %, or full speed if that is too slow.
//! - The setup survives a restart of the PC and goes with the power; nothing is
//!   written to a lasting memory. When Candela lets go, everything gets the state
//!   after power-on, whatever exit speed is set: the pump at 100 %, the fans
//!   constant. It lets go when it stops, when nothing is chosen any more and when one
//!   of MSI's programs starts, to which the service then leaves the speeds. If the
//!   cooler dropped out before that got through, the service asks for it once it is
//!   open again. A setup that isn't Candela's any more is left alone.
//! - Hardware monitors share a lock for a question and its answer; Candela takes it.
//!   The setup is read back every [`Timing::look`] and goes out again when it isn't
//!   Candela's any more.

mod wire;

#[cfg(test)]
mod tests;

use crate::corsair_guard::Guard;
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo};
use crate::laptop_usb::report_len;
use crate::listing::{Driven, READ_ONLY};
use crate::read_only::{ReadOnly, Source, answer, describe, drain, report_descriptor, sensor};
use crate::{Opened, SupportedDevice, device_nodes};
use candela_core::{
    Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, FanChannel, FanReading, FanSet,
    SensorKind, SensorReading, Weight,
};
use hidapi::HidApi;
use std::time::{Duration, Instant};
use wire::{Block, May, Message, PUMP, Run, SLOTS, Status};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "msi_coreliquid";
const VENDOR: &str = "MSI";
const VID: u16 = 0x0DB0;

/// The lock hardware monitors hold around a question and its answer.
const LOCK: &str = "Global\\Access_USB_Sensors";
const LOCK_MS: u32 = 500;

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        interface: None,
        usage_page: Some(0x0001),
        usage: Some(0x0000),
        collection: None,
        experimental: true,
    }
}

/// The coolers' controllers; not their screens, or `0416:3F00`, a cooler in its boot
/// loader.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x6A05, "MEG Coreliquid S360"),
    entry(0x6A04, "MEG Coreliquid S280"),
    entry(0x6A11, "Coreliquid X360"),
    entry(0x6A10, "Coreliquid X240"),
    // Two models each; the first id is the one a real D360 was seen with. Only read:
    // the one source of their speeds is a pull request nobody merged. The second id
    // isn't opened ([`not_driven`]).
    entry(0xEDFC, "MPG Coreliquid D360 and D240"),
    entry(0x3474, "MPG Coreliquid D360 and D240"),
    entry(0xB130, "MPG Coreliquid K360 and K240"),
    entry(0x6A15, "MPG Coreliquid D360"),
    entry(0x6A16, "MPG Coreliquid D240"),
];

/// What a USB id says about the cooler behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    S360,
    /// S280, X360 and X240.
    OtherSX,
    /// K360 and K240.
    K,
    /// Only read, and not asked for its model: the D360 and D240, whose one public
    /// driver is a pull request nobody merged, and two ids that MSI's own software
    /// doesn't know as a cooler's controller (questions 1 and 21).
    ReadOnly,
}

impl Family {
    fn of(pid: u16) -> Self {
        match pid {
            0x6A05 => Self::S360,
            0x6A04 | 0x6A10 | 0x6A11 => Self::OtherSX,
            0xB130 => Self::K,
            _ => Self::ReadOnly,
        }
    }

    /// Whether a cooler that gives this model number is one of this id's (section 0.1).
    fn fits(self, model: u8) -> bool {
        match self {
            Self::S360 => model == 0x30,
            // Nobody has a list of theirs: that it answers as it should is all there
            // is to go by (question 10).
            Self::OtherSX => true,
            Self::K => (0x30..=0x33).contains(&model),
            Self::ReadOnly => false,
        }
    }

    /// Whether a cooler of this model may be set: not a K240, which no public driver
    /// names (question 21).
    fn may_set(self, model: u8) -> bool {
        self.fits(model) && !(self == Self::K && model.is_multiple_of(2))
    }

    /// Which of an id's two models it is: the even numbers are the 240 mm ones.
    fn name(self, model: u8) -> Option<&'static str> {
        match (self, model.is_multiple_of(2)) {
            (Self::K, true) => Some("MPG Coreliquid K240"),
            (Self::K, false) => Some("MPG Coreliquid K360"),
            _ => None,
        }
    }
}

/// Why Candela sends nothing to a cooler with this id: no public driver knows it
/// (question 21).
fn not_driven(pid: u16) -> Option<&'static str> {
    (pid == 0x3474).then_some("no public driver knows this id")
}

/// The two coolers each of the D's ids `EDFC` and `3474` stands for.
const D_MODELS: [&str; 2] = ["MPG Coreliquid D360", "MPG Coreliquid D240"];

/// The models behind an entry and what Candela does with each, for the lists of
/// supported devices ([`crate::listed`]), by [`not_driven`], [`Family::of`] and
/// [`Family::may_set`]: an id that stands for two models names them apart.
pub(crate) fn listed(entry: &SupportedDevice) -> Vec<(&'static str, Driven)> {
    let Some(pid) = entry.pid else {
        return vec![(entry.name, Driven::All)];
    };
    let two = matches!(pid, 0xEDFC | 0x3474).then_some(D_MODELS);
    if not_driven(pid).is_some() {
        return two.map_or_else(|| vec![(entry.name, Driven::Not)], |m| m.map(|n| (n, Driven::Not)).to_vec());
    }
    match Family::of(pid) {
        Family::ReadOnly => two.map_or_else(|| vec![(entry.name, READ_ONLY)], |m| m.map(|n| (n, READ_ONLY)).to_vec()),
        // The K's model numbers: the odd ones are the K360, the even ones the K240.
        // Neither has a usable liquid temperature (section 4.1): reading drops it.
        Family::K => {
            use crate::Control::{Fans, Pump, Readings};
            let mut out: Vec<(&'static str, Driven)> = Vec::new();
            for model in 0x30..=0x33 {
                let driven = if Family::K.may_set(model) { Driven::Only(&[Fans, Pump]) } else { Driven::Only(&[Readings]) };
                if let Some(name) = Family::K.name(model).filter(|n| !out.iter().any(|(o, _)| o == n)) {
                    out.push((name, driven));
                }
            }
            out
        }
        Family::S360 | Family::OtherSX => vec![(entry.name, Driven::All)],
    }
}

/// A smaller change of a duty (points) isn't sent, except to full speed.
const STEP: u8 = 2;
/// Setups in a row the cooler doesn't take before [`Timing::rest`].
const TRIES: u32 = 3;
/// How often a setup is read back that may be an answer to another program.
const READS: u32 = 4;
const NOT_LEFT: &str = "the cooler didn't take its last setup";
/// The liquid's temperature that takes everything to full speed (Candela's usual
/// critical one for a cooler's liquid), and the one below which that ends.
const HOT: f64 = 60.0;
const COOL: f64 = 57.0;

#[derive(Clone, Copy)]
struct Timing {
    answer: Duration,
    /// Between the two messages of a setup.
    halves: Duration,
    /// After a message without an answer.
    settle: Duration,
    /// Between two setups.
    pace: Duration,
    /// After a setup the cooler didn't take [`TRIES`] times, a hand-back that failed,
    /// or a question for its model without an answer.
    rest: Duration,
    /// Between two looks whether the cooler still has Candela's setup.
    look: Duration,
    /// A temperature that hasn't been known for this long is gone. (Fan control tells
    /// them every second; a slow device may hold it up for three.)
    lost: Duration,
}

impl Timing {
    const REAL: Self = Self {
        // Answers come in about 8 ms.
        answer: Duration::from_millis(250),
        halves: Duration::from_millis(60),
        settle: Duration::from_millis(10),
        pace: Duration::from_secs(1),
        rest: Duration::from_secs(30),
        look: Duration::from_secs(5),
        lost: Duration::from_secs(5),
    };
}

/// The fans and the pump as the user sees them.
struct Channel {
    id: &'static str,
    name: &'static str,
    /// The slots it sets; the first one that turns stands for it in readings.
    slots: &'static [usize],
}

const CHANNELS: [Channel; 3] = [
    // One group on the S360; on the others Candela sets them alike.
    Channel {
        id: "radiator",
        name: "Radiator fans",
        slots: &[0, 1, 2],
    },
    Channel {
        id: "cap",
        name: "Pump cap fan",
        slots: &[3],
    },
    Channel {
        id: "pump",
        name: "Pump",
        slots: &[PUMP],
    },
];

struct Cooler<I> {
    io: I,
    guard: Guard,
    info: DeviceInfo,
    timing: Timing,
    family: Family,
    /// What it may be sent, by its answer to the model question.
    may: May,
    /// When that question was last asked, while it has no answer.
    unnamed: Option<Instant>,
    status: Option<Status>,
    /// The last message that went out, which the gate looks at ([`wire::allowed`]).
    last: Message,
    /// Fan control said something since the last flush. In a round without a word
    /// nobody runs the cooler, and it is let go of.
    asked: bool,
    /// Fans that were seen turning.
    turned: [bool; SLOTS],
    /// What Candela wants of each of [`CHANNELS`]; `None`: nobody chose it.
    wants: [Option<Run>; CHANNELS.len()],
    /// What the slots nobody chose get, while Candela runs any, as far as it is known.
    others: [Option<Run>; SLOTS],
    /// What the cooler last took.
    given: Option<[Run; SLOTS]>,
    /// When the setup was last read back.
    looked: Option<Instant>,
    /// When a setup last went out; `None`: the cooler has none of Candela's.
    wrote: Option<Instant>,
    /// It wasn't let go of yet since it was opened: an exit setting may be for a setup
    /// from before that, which is still in it.
    fresh: bool,
    /// Letting go failed in this round already, so its other commands don't try again:
    /// fan control waits only so long, and all fans with it.
    tried: bool,
    missed: u32,
    /// Why the last setup failed: told to the service with its next command.
    failed: Option<DeviceError>,
    /// The liquid is too hot, until it is below [`COOL`].
    hot: bool,
    /// When the liquid's temperature was last known, at first when the cooler was
    /// opened; `None` for a K cooler, which has none.
    liquid_at: Option<Instant>,
    /// When fan control last told the temperature that counts here.
    told_at: Option<Instant>,
    /// It told the CPU's once: the graphics card's doesn't count any more.
    knows_cpu: bool,
}

impl<I: HidIo> Cooler<I> {
    /// Asks which model it is, where the collection has that question's report, and
    /// reads the first status.
    fn open(
        io: I,
        guard: Guard,
        info: DeviceInfo,
        timing: Timing,
        family: Family,
        has_model: bool,
    ) -> DeviceResult<Self> {
        let mut c = Self {
            io,
            guard,
            info,
            timing,
            family,
            may: May::Read,
            unnamed: None,
            status: None,
            last: [0; wire::LEN],
            asked: false,
            turned: [false; SLOTS],
            wants: [None; CHANNELS.len()],
            others: [None; SLOTS],
            given: None,
            looked: None,
            wrote: None,
            fresh: true,
            tried: false,
            missed: 0,
            failed: None,
            hot: false,
            liquid_at: (family != Family::K).then(Instant::now),
            told_at: None,
            knows_cpu: false,
        };
        match family {
            Family::ReadOnly => {}
            _ if has_model => c.identify()?,
            _ => tracing::info!("{}: it can't be asked for its model", c.info.name),
        }
        // One answer may get lost.
        match c.read() {
            Err(DeviceError::Timeout) => c.read()?,
            read => read?,
        }
        Ok(c)
    }

    /// Asks for its model number, which decides whether its speeds may be set. No
    /// answer decides nothing: [`Source::read`] asks again.
    fn identify(&mut self) -> DeviceResult<()> {
        let first = self.unnamed.replace(Instant::now()).is_none();
        let mut said = Err(DeviceError::Timeout);
        // A second time also after one that doesn't fit: another program that asks for
        // the firmware at the same moment gets an answer that looks the same.
        for _ in 0..2 {
            let model = |r: &[u8]| Some(wire::model(r));
            said = self.ask(wire::model_question(), wire::MODEL_ANSWER, model);
            if matches!(said, Ok(Some(n)) if self.family.fits(n)) {
                break;
            }
        }
        let number = match said {
            Ok(number) => number,
            Err(DeviceError::Timeout) => {
                if first {
                    let name = &self.info.name;
                    tracing::info!("{name}: only read until it says which model it is");
                }
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        self.unnamed = None;
        let Some(model) = number.filter(|&n| self.family.fits(n)) else {
            tracing::info!(
                "{}: model number {number:02X?}, not one of its own, so it is only read",
                self.info.name
            );
            return Ok(());
        };
        tracing::info!("{}: model number {model:02X}", self.info.name);
        if let Some(name) = self.family.name(model) {
            self.info.name = format!("{VENDOR} {name}");
        }
        if !self.family.may_set(model) {
            let name = &self.info.name;
            tracing::info!("{name}: no public driver sets it, so it is only read");
            return Ok(());
        }
        self.may = match self.family {
            Family::K => May::SetAndFeed,
            _ => May::Set,
        };
        Ok(())
    }

    /// Whether fan control may run it.
    fn settable(&self) -> bool {
        self.may != May::Read
    }

    /// The slot whose readings a channel shows: the first one with a fan.
    fn stands_for(&self, c: &Channel) -> usize {
        let turns = c.slots.iter().copied().find(|&s| self.turned[s]);
        turns.unwrap_or(c.slots[0])
    }

    /// A channel's speed: the slowest of its fans that have turned once, so that one
    /// that stands still shows; the first slot's while none has turned.
    fn speed(&self, c: &Channel) -> Option<u32> {
        let rpm = |slot: usize| self.status.and_then(|s| s.rpm[slot]).map(u32::from);
        let turned = c.slots.iter().copied().filter(|&s| self.turned[s]);
        turned.filter_map(rpm).min().or_else(|| rpm(self.stands_for(c)))
    }

    /// The only write. Nothing else goes to the cooler: no feature report, the ring's
    /// among them (question 28).
    fn send(&mut self, m: Message) -> DeviceResult<()> {
        wire::allowed(&m, self.may, &self.last).map_err(DeviceError::Protocol)?;
        self.io.write(&m)?;
        self.last = m;
        Ok(())
    }

    /// A question and what `parse` takes from the answer that starts with `head`.
    fn ask<T>(
        &mut self,
        m: Message,
        head: [u8; 2],
        parse: impl Fn(&[u8]) -> Option<T>,
    ) -> DeviceResult<T> {
        let _held = self.guard.lock(LOCK_MS).ok_or(DeviceError::Timeout)?;
        drain(&mut self.io)?;
        self.send(m)?;
        answer(&mut self.io, self.timing.answer, |r| {
            r.starts_with(&head).then(|| parse(r)).flatten()
        })
    }

    fn status_now(&mut self) -> DeviceResult<Status> {
        self.ask(wire::question(wire::STATUS), wire::STATUS, wire::status)
    }

    fn setup_now(&mut self) -> DeviceResult<[Block; SLOTS]> {
        self.ask(wire::question(wire::SETUP), wire::SETUP, wire::blocks)
    }

    /// Sends a setup and reads it back: whether the cooler has it.
    fn put(&mut self, runs: &[Run; SLOTS]) -> DeviceResult<bool> {
        self.wrote = Some(Instant::now());
        // Not known until it is read back.
        self.given = None;
        let [duties, temperatures] = wire::setup(runs);
        {
            // A program that never lets go of the lock doesn't keep the pump's speed
            // from being set: without it the setup goes out all the same.
            let _held = self.guard.lock(LOCK_MS);
            self.send(duties)?;
            std::thread::sleep(self.timing.halves);
            self.send(temperatures)?;
            if self.may == May::SetAndFeed && *runs == [Run::PowerOn; SLOTS] {
                std::thread::sleep(self.timing.settle);
                self.send(wire::feed())?;
            }
            std::thread::sleep(self.timing.settle);
        }
        let taken = self.runs(runs)?;
        if taken {
            self.given = Some(*runs);
        }
        Ok(taken)
    }

    /// Reads the setup back: whether it is `runs`. A second time if it isn't, and up to
    /// [`READS`] times while it looks like the answer to another program's question for
    /// the temperatures, which starts the same.
    fn runs(&mut self, runs: &[Run; SLOTS]) -> DeviceResult<bool> {
        self.looked = Some(Instant::now());
        for n in 1.. {
            let now = self.setup_now()?;
            if now.iter().zip(runs).all(|(b, run)| b.is(*run)) {
                return Ok(true);
            }
            let other = (0..SLOTS).any(|slot| now[slot].may_be_temperatures(slot));
            if n >= if other { READS } else { 2 } {
                break;
            }
        }
        Ok(false)
    }

    /// Whether a temperature that was last known then is gone.
    fn lost(&self, known: Option<Instant>) -> bool {
        known.is_some_and(|t| t.elapsed() >= self.timing.lost)
    }

    /// What the slots nobody chose get: read once, from what they do now.
    fn others(&mut self) -> DeviceResult<[Run; SLOTS]> {
        if self.others.contains(&None) {
            let setup = self.setup_now()?;
            let duty = self.status_now()?.duty;
            for (s, run) in self.others.iter_mut().enumerate() {
                run.get_or_insert(setup[s].keep(s, duty[s]));
            }
        }
        Ok(self.others.map(|run| run.unwrap_or(Run::PowerOn)))
    }

    /// The slots as Candela wants them.
    fn wanted(&mut self) -> DeviceResult<[Run; SLOTS]> {
        let others = self.others();
        if self.hot || self.lost(self.liquid_at) {
            // Whether the others could be read or not.
            return Ok([Run::FULL; SLOTS]);
        }
        let mut runs = match others {
            // Fan control has an answer of its own for its channels.
            _ if self.lost(self.told_at) => [Run::FULL; SLOTS],
            Ok(others) => others,
            // Full speed for a channel doesn't wait until the others can be read.
            Err(_) if self.wants.contains(&Some(Run::FULL)) => [Run::PowerOn; SLOTS],
            Err(e) => return Err(e),
        };
        for (channel, want) in CHANNELS.iter().zip(self.wants) {
            for &slot in channel.slots {
                runs[slot] = want.unwrap_or(runs[slot]);
            }
        }
        Ok(runs)
    }

    /// Whether the change is worth a setup.
    fn is_due(given: &[Run; SLOTS], want: &[Run; SLOTS]) -> bool {
        given.iter().zip(want).any(|(g, w)| match (g, w) {
            (Run::Fixed(g), Run::Fixed(w)) => g.abs_diff(*w) >= STEP || (*w == 100 && *g != 100),
            _ => g != w,
        })
    }

    /// Now and then looks whether the cooler still has Candela's setup.
    fn check(&mut self) -> DeviceResult<()> {
        let Some(given) = self.given else {
            return Ok(());
        };
        if self.looked.is_some_and(|t| t.elapsed() < self.timing.look) {
            return Ok(());
        }
        if !self.runs(&given)? {
            tracing::info!(
                "{}: something else set its speeds; Candela's go out again",
                self.info.name
            );
            self.others = [None; SLOTS];
            self.forget();
        }
        Ok(())
    }

    /// Sends what fan control wants, at most once a second.
    fn flush(&mut self) -> DeviceResult<()> {
        if self.wants.iter().all(Option::is_none) {
            return Ok(());
        }
        let checked = self.check();
        let want = self.wanted()?;
        if self.given.is_some_and(|g| !Self::is_due(&g, &want)) {
            // It has what is wanted.
            self.missed = 0;
            return checked;
        }
        // Full speed waits neither for an answer nor for a cooler that took nothing
        // lately.
        let given = self.given.unwrap_or([Run::PowerOn; SLOTS]);
        let rush = (0..SLOTS).any(|s| want[s] == Run::FULL && given[s] != Run::FULL);
        if !rush {
            checked?;
        }
        // Nor does it rest at a speed below the one that is wanted.
        let slow = outruns(&want) && self.given != Some([Run::FULL; SLOTS]);
        let wait = if self.missed >= TRIES && !rush && !slow {
            self.timing.rest
        } else {
            self.timing.pace
        };
        if self.wrote.is_some_and(|t| t.elapsed() < wait) {
            return Ok(());
        }
        self.bring_about(want)
    }

    fn bring_about(&mut self, want: [Run; SLOTS]) -> DeviceResult<()> {
        let failed = match self.put(&want) {
            Ok(true) => {
                self.missed = 0;
                return Ok(());
            }
            Ok(false) => DeviceError::Io("the cooler didn't take the speeds".into()),
            Err(e) => e,
        };
        self.missed += 1;
        tracing::warn!("{}: its speeds weren't set: {failed}", self.info.name);
        // Half of it may have gone out, or all of it: nothing is taken back that runs
        // faster than after power-on.
        let all = outruns(&want);
        let safe = want.map(|w| {
            if all || w == Run::FULL {
                Run::FULL
            } else {
                Run::PowerOn
            }
        });
        if !matches!(self.put(&safe), Ok(true)) {
            let name = &self.info.name;
            tracing::warn!("{name}: it didn't take a safe setup either");
        }
        Err(failed)
    }

    /// Nobody runs the cooler any more: it gets its last setup, unless another program
    /// has set it since.
    fn let_go(&mut self) -> DeviceResult<()> {
        self.wants = [None; CHANNELS.len()];
        (self.others, self.failed) = ([None; SLOTS], None);
        if self.wrote.is_none() {
            return Ok(());
        }
        // One that can't be read may still be Candela's, and so may one like it when the
        // last wasn't read back.
        let theirs = match self.given {
            Some(given) => matches!(self.runs(&given), Ok(false)),
            None => self
                .setup_now()
                .is_ok_and(|now| !now.iter().all(|b| b.may_be_ours())),
        };
        if theirs {
            let name = &self.info.name;
            tracing::info!("{name}: something else set its speeds, so they stay");
            self.forget();
            return Ok(());
        }
        self.leave()
    }

    /// The last setup: the state after power-on.
    fn leave(&mut self) -> DeviceResult<()> {
        self.wants = [None; CHANNELS.len()];
        let runs = [Run::PowerOn; SLOTS];
        // Before a sleep nobody comes by again, so there are two tries.
        if !matches!(self.put(&runs), Ok(true)) && !self.put(&runs)? {
            return Err(DeviceError::Io(NOT_LEFT.into()));
        }
        self.forget();
        Ok(())
    }

    /// The cooler has nothing of Candela's any more.
    fn forget(&mut self) {
        (self.wrote, self.given, self.missed) = (None, None, 0);
    }
}

/// Whether a slot was asked for more than the state after power-on gives it.
fn outruns(want: &[Run; SLOTS]) -> bool {
    let more = |(want, given): (&Run, u8)| matches!(want, Run::Fixed(d) if *d > given);
    want.iter().zip(wire::POWER_ON).any(more)
}

impl<I: HidIo> Source for Cooler<I> {
    fn facts(&self) -> candela_core::Facts {
        // Every one of them reads its coolant's temperature.
        candela_core::Facts { coolant: true, ..Default::default() }
    }

    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn notes(&self) -> Vec<String> {
        if self.unnamed.is_some() {
            return vec!["Untested. Only read until the cooler says which model it is.".into()];
        }
        if !self.settable() {
            return vec!["Untested. Candela only reads this cooler.".into()];
        }
        vec![
            "Untested. The pump never gets less than 60 %, a fan never less than 20 %.".into(),
            "When Candela lets go, the pump runs at 100 %.".into(),
            "While MSI Center runs, Candela leaves the speeds to it.".into(),
        ]
    }

    /// It may have lost its setup with the power: it is read and sent afresh.
    fn wake(&mut self) -> DeviceResult<()> {
        self.wants = [None; CHANNELS.len()];
        self.others = [None; SLOTS];
        (self.given, self.missed) = (None, 0);
        // The temperatures known before have until then to come back.
        for known in [&mut self.liquid_at, &mut self.told_at] {
            *known = known.map(|_| Instant::now());
        }
        Ok(())
    }

    fn read(&mut self) -> DeviceResult<()> {
        let rest = self.timing.rest;
        if self.unnamed.is_some_and(|t| t.elapsed() >= rest) {
            self.identify()?;
        }
        let mut status = self.status_now()?;
        if self.family == Family::K {
            // Not a usable one (section 4.1).
            status.liquid = None;
        }
        for (turned, rpm) in self.turned.iter_mut().zip(status.rpm) {
            *turned |= rpm.is_some_and(|rpm| rpm > 0);
        }
        if let Some(t) = status.liquid {
            self.liquid_at = Some(Instant::now());
            self.hot = t >= if self.hot { COOL } else { HOT };
        }
        self.status = Some(status);
        Ok(())
    }

    /// Fan control tells none of them while one is critical.
    fn tell_temperatures(&mut self, cpu: Option<f32>, gpu: Option<f32>) {
        self.knows_cpu |= cpu.is_some();
        if cpu.or(gpu.filter(|_| !self.knows_cpu)).is_some() {
            self.told_at = Some(Instant::now());
        }
    }

    fn sensors(&self) -> Vec<SensorReading> {
        use SensorKind::{Fan, Load, Temperature};
        let Some(s) = self.status else {
            return Vec::new();
        };
        let of = |key: &str, kind, label: String, v| sensor(&self.info, key, kind, label, v);
        let mut out = Vec::new();
        if let Some(t) = s.liquid {
            out.push(of("liquid", Temperature, "Liquid temperature".into(), t));
        }
        for (n, t) in (1..).zip(s.probes) {
            if let Some(t) = t {
                let (key, label) = (format!("probe{n}"), format!("Probe {n}"));
                out.push(of(&key, Temperature, label, f64::from(t)));
            }
        }
        let runs = self.settable();
        for slot in 0..SLOTS {
            // Shown with its fan channel.
            if runs && CHANNELS.iter().any(|c| self.stands_for(c) == slot) {
                continue;
            }
            let (key, label) = match slot {
                PUMP => ("pump".to_string(), "Pump".to_string()),
                3 => ("cap".to_string(), "Pump cap fan".to_string()),
                // Whether there is a second or third one shows once it turns.
                n if n > 0 && !self.turned[n] => continue,
                n => (format!("fan{}", n + 1), format!("Radiator fan {}", n + 1)),
            };
            if let Some(rpm) = s.rpm[slot] {
                out.push(of(&key, Fan, label.clone(), f64::from(rpm)));
            }
            let (key, label) = (format!("{key}_duty"), format!("{label} duty"));
            out.push(of(&key, Load, label, f64::from(s.duty[slot])));
        }
        out
    }

    fn warning(&self) -> Option<String> {
        let text = if self.missed >= TRIES {
            "The cooler doesn't take the speeds."
        } else if self.given.is_none() {
            return None;
        } else if self.hot {
            "The liquid is hot: everything runs at full speed."
        } else if self.lost(self.liquid_at) {
            "No liquid temperature: everything runs at full speed."
        } else if self.lost(self.told_at) && self.wants.contains(&None) {
            "Critical or missing temperature: fans without a setting run at full speed."
        } else {
            return None;
        };
        Some(text.into())
    }

    fn warning_weight(&self) -> Weight {
        // The cooler doesn't take the speeds, or the liquid is hot.
        if self.missed >= TRIES || (self.given.is_some() && self.hot) { Weight::Danger } else { Weight::Hint }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.tried = false;
        self.let_go()
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        CHANNELS
            .iter()
            .filter(|_| self.settable())
            .map(|c| {
                let floor = f32::from(wire::floor(c.slots[0]));
                if c.slots == [PUMP] {
                    FanChannel::pump(c.id, c.name, floor)
                } else {
                    FanChannel::fan(c.id, c.name, c.slots.len() as u8).with_min_duty(floor)
                }
                .always_handed_back()
                // Handed back, also by a fresh process that didn't set it: the state
                // after power-on goes out with the readings, and the release keeps it
                // (`the_emergency_service_hands_everything_back_with_one_set`).
                .rescued_by_one_set()
            })
            .collect()
    }

    /// Notes what is wanted; one setup for all goes out with the next readings, or
    /// here once the last channel is let go of.
    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        if self.unnamed.is_some() && !self.tried {
            // The service may have an exit setting to make up for.
            self.identify()?;
            self.tried = self.unnamed.is_some();
        }
        let c = CHANNELS
            .iter()
            .position(|c| self.may != May::Read && c.id == channel)
            .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))?;
        let floor = f32::from(wire::floor(CHANNELS[c].slots[0]));
        self.asked = true;
        let exit = self.wants[c] == Some(Run::PowerOn);
        self.wants[c] = match set {
            FanSet::Duty(d) if d.is_nan() => Some(Run::FULL),
            FanSet::Duty(d) => Some(Run::Fixed(d.round().clamp(floor, 100.0) as u8)),
            FanSet::Hardware => Some(Run::PowerOn),
            FanSet::Release => None,
        };
        if set == FanSet::Release {
            if self.wants.iter().all(Option::is_none) {
                if self.tried {
                    return Err(DeviceError::Io(NOT_LEFT.into()));
                }
                if exit && std::mem::take(&mut self.fresh) {
                    self.wrote.get_or_insert_with(Instant::now);
                }
                let done = self.let_go();
                self.tried = done.is_err();
                return done;
            }
            for &slot in CHANNELS[c].slots {
                self.others[slot] = Some(Run::PowerOn);
            }
        }
        self.failed.take().map_or(Ok(()), Err)
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        self.tried = false;
        let rest = self.timing.rest;
        // What the cooler didn't take as its last is tried again, not in every round.
        let left = self.given.is_none() && self.wrote.is_some_and(|t| t.elapsed() >= rest);
        if std::mem::take(&mut self.asked) {
            self.failed = self.flush().err();
        } else if (left || self.wants.iter().any(Option::is_some))
            && let Err(e) = self.let_go()
        {
            tracing::warn!("{}: {e}", self.info.name);
        }
        if !self.settable() {
            return Vec::new();
        }
        CHANNELS
            .iter()
            .map(|c| {
                let slot = self.stands_for(c);
                FanReading::new(
                    c.id,
                    self.speed(c),
                    self.status.map(|s| f32::from(s.duty[slot])),
                )
            })
            .collect()
    }
}

/// Opens the controller of a cooler whose reports fit.
pub fn open(api: &HidApi, found: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_device(api, found, entry), Vec::new())
}

fn open_device(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let (vid, pid) = (found.vendor_id(), found.product_id());
    if (vid, Some(pid)) != (VID, entry.pid) {
        return Err(format!("{DRIVER}: opens each id only as itself"));
    }
    if let Some(why) = not_driven(pid) {
        let name = entry.name;
        return Err(format!("{VENDOR} {name}: Candela doesn't drive it and sends it nothing: {why}"));
    }
    if let Some(why) = device_nodes::kernel_has_it(&found.path().to_string_lossy()) {
        return Err(why);
    }
    let io = hid_util::open_device(api, found)?;
    let desc = report_descriptor(&io)?;
    let has_model = check_descriptor(&desc)?;
    let id = hid_util::device_id(DRIVER, found);
    let info = describe(found, id, (VENDOR, entry.name), DeviceKind::Cooler, DRIVER);
    let guard = Guard::named(LOCK, VENDOR);
    let family = Family::of(pid);
    let cooler = Cooler::open(io, guard, info, Timing::REAL, family, has_model)
        .map_err(|e| format!("{VENDOR} {}: {e}", entry.name))?;
    Ok(Box::new(ReadOnly::new(cooler)))
}

/// Report `D0` of 64 bytes both ways (section 3), and whether it has the model
/// question's report too.
fn check_descriptor(desc: &[u8]) -> Result<bool, String> {
    let lens = |id| [Kind::Output, Kind::Input].map(|k| report_len(desc, k, id));
    if lens(wire::ID) != [Some(wire::LEN); 2] {
        return Err(format!(
            "its reports ({:?}) aren't a Coreliquid's; Candela sends nothing to it",
            lens(wire::ID)
        ));
    }
    Ok(lens(wire::MODEL_ID) == [Some(wire::LEN); 2])
}

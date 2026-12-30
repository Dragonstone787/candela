//! The hot spot of RTX 50 cards and the memory temperatures of RTX 30, 40 and 50
//! cards on Windows, through PawnIO's signed `Nvidia` module.
//!
//! NVIDIA's own interfaces keep both to themselves on RTX 50 cards, and the memory
//! on RTX 40 (`docs/protocols/nvapi-thermal-sensors.md`, section 9). The module reads
//! them from the card's registers. It has two functions and **neither writes**: this
//! file can't change anything on a card. The driver is the one Candela reads the CPU
//! temperature with already ([`crate::pawnio`]); without it the values are missing, as
//! they were.
//!
//! - [`FN_THERMAL`]: in `[bus, device, function]`, out six channels. Channel 0 is the
//!   hot spot, valid with bit 30 set, in 1/256 °C in the low 16 bits. GB202, GB203,
//!   GB205, GB206 and GB207 (RTX 50) only.
//! - [`FN_MEMORY`]: the same input, out a topology word, the number of places (48) and
//!   whole °C for each place; the lowest 32-bit number where no sensor is. Which chip a
//!   place belongs to isn't known, and Candela claims nothing about it.
//!
//! An opened module keeps one card's registers mapped, so every card gets a handle of
//! its own. The sensors and the GPU page share it, with one reading a second between
//! them ([`Cards`]). It closes with its last user, and while an auto-profile rule keeps
//! Candela off the kernel driver ([`KERNEL_PAUSED`]).

// Only Windows has PawnIO; the logic is tested everywhere.
#![cfg_attr(not(windows), allow(dead_code))]

use crate::nvapi_monitor::{self, Generation};
use crate::pawnio::{E_NOT_SUPPORTED, KERNEL_PAUSED, OpenError, PawnIoExec};
use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// The module file, shipped next to `candela.exe`.
pub const MODULE_FILE: &str = "Nvidia.bin";
pub const FN_THERMAL: &str = "ioctl_read_thermal_registers";
pub const FN_MEMORY: &str = "ioctl_read_memory_temperatures";
/// Cells the functions return.
const THERMAL_OUT: usize = 6;
const MEMORY_OUT: usize = 50;
/// Where the places start in [`FN_MEMORY`]'s answer, after the topology and the count.
const MEMORY_FIRST: usize = 2;
/// Set in a thermal channel that holds a temperature.
const VALID: u32 = 1 << 30;

/// Values outside this range are read errors, not temperatures.
const PLAUSIBLE: RangeInclusive<f64> = 1.0..=130.0;
/// A card is read this often at most, however many ask.
const EVERY: Duration = Duration::from_secs(1);
/// A reader that asks every second may come this much early.
const EARLY: Duration = Duration::from_millis(50);
/// Wait before the next attempt after the n-th failure in a row (the last one
/// repeats), as for the CPU temperature.
const BACKOFF: [Duration; 3] = [Duration::from_secs(10), Duration::from_secs(30), Duration::from_secs(60)];

const LOG: &str = "NVIDIA temperatures (PawnIO)";

/// Where a card sits on the PCI bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

/// The generations the module knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chips {
    /// RTX 30: NVAPI gives the hot spot and, on GDDR6X cards, the memory.
    Ampere,
    /// RTX 40: NVAPI gives the hot spot.
    Ada,
    /// RTX 50: NVAPI gives neither.
    Blackwell,
}

impl Chips {
    /// From the name NVML or NVAPI reports; `None` for a card the module isn't asked about.
    pub fn of(name: &str) -> Option<Self> {
        let lower = name.to_ascii_lowercase();
        // The workstation cards: "RTX A6000", "RTX 6000 Ada Generation".
        let ampere = lower.contains("geforce rtx 30")
            || lower.split_once("rtx a").is_some_and(|(_, n)| n.starts_with(|c: char| c.is_ascii_digit()));
        match nvapi_monitor::generation(name) {
            Generation::Blackwell => Some(Self::Blackwell),
            Generation::Ada => Some(Self::Ada),
            Generation::Older if lower.contains("ada generation") => Some(Self::Ada),
            Generation::Older => ampere.then_some(Self::Ampere),
        }
    }

    /// What the module is asked for, in the user's words.
    fn what(self) -> &'static str {
        match self {
            Self::Blackwell => "the graphics card's hot spot and memory temperatures",
            Self::Ampere | Self::Ada => "the graphics card's memory temperatures",
        }
    }
}

/// One of a card's memory sensors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MemorySensor {
    /// The module's number for its place, from 0.
    pub id: u8,
    pub c: f64,
}

/// One reading of a card.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Temps {
    pub hotspot_c: Option<f64>,
    /// The places that have a sensor, in the module's order.
    pub memory: Vec<MemorySensor>,
}

impl Temps {
    /// The hottest memory sensor.
    pub fn memory_c(&self) -> Option<f64> {
        self.memory.iter().map(|s| s.c).reduce(f64::max)
    }
}

/// Why values are missing that the card has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    PawnioMissing,
    /// PawnIO refused the module: an older PawnIO than it needs, as far as Candela can tell.
    PawnioOld,
    NoRights,
    Paused,
    Failed,
}

impl Why {
    /// As the API writes it.
    pub fn code(self) -> &'static str {
        match self {
            Self::PawnioMissing => "pawnio_missing",
            Self::PawnioOld => "pawnio_old",
            Self::NoRights => "no_rights",
            Self::Paused => "paused",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub why: Why,
    pub message: String,
}

impl Note {
    fn nothing(message: &str) -> Self {
        Self { why: Why::Failed, message: message.into() }
    }
}

/// What a reader gets: the values, and why some are missing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub temps: Temps,
    pub note: Option<Note>,
}

/// The hot spot in a thermal answer.
fn hotspot(out: &[u64]) -> Option<f64> {
    let raw = *out.first()? as u32;
    let c = f64::from(raw & 0xFFFF) / 256.0;
    (raw & VALID != 0 && PLAUSIBLE.contains(&c)).then_some(c)
}

/// The sensors in a memory answer.
fn memory(out: &[u64]) -> Vec<MemorySensor> {
    let count = out.get(1).map_or(0, |&n| n.min(MEMORY_OUT as u64) as usize);
    out.iter()
        .skip(MEMORY_FIRST)
        .take(count)
        .enumerate()
        .map(|(i, &raw)| MemorySensor { id: i as u8, c: f64::from(raw as u32 as i32) })
        .filter(|s| PLAUSIBLE.contains(&s.c))
        .collect()
}

/// What the user is told when the module would not open, and whether trying again
/// can help before Candela restarts.
fn open_failure(error: &OpenError, what: &str) -> (Note, bool) {
    let (why, message, again) = match error {
        OpenError::NotInstalled => (
            Why::PawnioMissing,
            format!(
                "PawnIO is not installed, so Candela can't read {what}. Install it from \
                 https://pawnio.eu (or run `winget install namazso.PawnIO`)."
            ),
            true,
        ),
        OpenError::NotElevated => (
            Why::NoRights,
            format!(
                "Candela runs without administrator rights, which PawnIO needs to read {what}. Use \
                 Run with administrator rights on the Devices page (or run `candela install`)."
            ),
            false,
        ),
        OpenError::ModuleMissing { dir, error } => (
            Why::Failed,
            format!(
                "{MODULE_FILE} not found in {} ({error}), so Candela can't read {what}. It comes with \
                 Candela for Windows: put it back next to candela.exe (it is also in the signed \
                 PawnIO.Modules release, https://github.com/namazso/PawnIO.Modules/releases).",
                dir.display()
            ),
            true,
        ),
        OpenError::ModuleInvalid { path } => (
            Why::Failed,
            format!(
                "{} is not a PawnIO module; replace it with the one that comes with Candela to read {what}.",
                path.display()
            ),
            true,
        ),
        OpenError::LibraryLoad { path, error } => (
            Why::Failed,
            format!("cannot load {}: {error}; reinstall PawnIO to read {what}.", path.display()),
            true,
        ),
        OpenError::LibraryFunctions { path } => (
            Why::PawnioOld,
            format!("{} lacks the PawnIO functions; reinstall PawnIO to read {what}.", path.display()),
            true,
        ),
        OpenError::Open(code) => (
            Why::Failed,
            format!(
                "cannot open the PawnIO driver (0x{code:08X}); reinstall PawnIO or restart Windows to \
                 read {what}."
            ),
            true,
        ),
        OpenError::Load { code: E_NOT_SUPPORTED, .. } => (
            Why::Failed,
            format!("PawnIO's Nvidia module doesn't support this PC, so Candela can't read {what}."),
            false,
        ),
        OpenError::Load { path, code } => (
            Why::PawnioOld,
            format!(
                "PawnIO refused {} (0x{code:08X}). It may be too old for it: update PawnIO to read {what}.",
                path.display()
            ),
            true,
        ),
    };
    (Note { why, message }, again)
}

/// What the readers need from the system.
pub trait Platform: Send + 'static {
    type Exec: PawnIoExec + 'static;
    /// Opens PawnIO with the module blob `file` loaded.
    fn open_module(&mut self, file: &str) -> Result<Self::Exec, OpenError>;
}

/// Something that may fail: when it is tried again, and why it failed.
#[derive(Debug, Default)]
struct Attempt {
    /// The last one worked: a single failure after it is tried again with the next
    /// reading, so a hiccup doesn't cost ten seconds of values.
    fine: bool,
    failures: usize,
    next: Option<Instant>,
    /// No more attempts: nothing changes before Candela restarts.
    given_up: bool,
    note: Option<Note>,
    /// The last failure logged, so a repeated one is logged once.
    logged: Option<String>,
}

impl Attempt {
    fn due(&self, now: Instant) -> bool {
        !self.given_up && self.next.is_none_or(|t| now >= t)
    }

    fn worked(&mut self) {
        *self = Self { fine: true, ..Self::default() };
    }

    fn failed(&mut self, now: Instant, note: Note, again: bool) {
        self.given_up = !again;
        if std::mem::take(&mut self.fine) {
            self.next = None;
        } else {
            self.next = Some(now + BACKOFF[self.failures.min(BACKOFF.len() - 1)]);
            self.failures += 1;
        }
        if self.logged.as_deref() != Some(note.message.as_str()) {
            tracing::info!("{LOG}: {}", note.message);
            self.logged = Some(note.message.clone());
        }
        self.note = Some(note);
    }

    /// Tried again at the next chance, whatever was waited for.
    fn at_once(&mut self) {
        if !self.given_up {
            self.next = None;
            self.note = None;
        }
    }
}

/// Reads one card.
struct Reader<P: Platform> {
    platform: P,
    at: Location,
    chips: Chips,
    name: String,
    session: Option<P::Exec>,
    opening: Attempt,
    thermal: Attempt,
    memory: Attempt,
    /// The last reading, and when the next may be taken.
    last: Temps,
    due: Option<Instant>,
    /// Set while PawnIO must not be used.
    paused: &'static AtomicBool,
    was_paused: bool,
    /// The log says that this card is read.
    said: bool,
}

impl<P: Platform> Reader<P> {
    fn new(platform: P, at: Location, chips: Chips, name: &str, paused: &'static AtomicBool) -> Self {
        Self {
            platform,
            at,
            chips,
            name: name.to_string(),
            session: None,
            opening: Attempt::default(),
            thermal: Attempt::default(),
            memory: Attempt::default(),
            last: Temps::default(),
            due: None,
            paused,
            was_paused: false,
            said: false,
        }
    }

    /// Closes the handle, which unloads the module, while PawnIO must not be used.
    /// Whether that is so.
    fn let_go(&mut self) -> bool {
        if !self.paused.load(Ordering::SeqCst) {
            return false;
        }
        if self.session.take().is_some() {
            tracing::info!("{LOG}: closed for the {} while a game runs (a rule pauses SMBus devices)", self.name);
            self.said = false;
        }
        self.last = Temps::default();
        self.was_paused = true;
        true
    }

    fn read(&mut self, now: Instant) -> Answer {
        if self.let_go() {
            let message = format!(
                "Paused while a game runs: an auto-profile rule pauses SMBus devices, so Candela stays \
                 away from PawnIO (and doesn't read {}) until the game exits",
                self.chips.what()
            );
            return self.answer(Some(Note { why: Why::Paused, message }));
        }
        if std::mem::take(&mut self.was_paused) {
            // Back: read again now rather than after a pending wait.
            self.opening.at_once();
            self.thermal.at_once();
            self.memory.at_once();
            self.due = None;
        }
        if self.due.is_none_or(|due| now + EARLY >= due) {
            // From when it was due, so that readers who come early don't add up.
            self.due = Some(self.due.map_or(now, |due| due.max(now)) + EVERY);
            self.last = self.take(now);
        }
        let note = [&self.opening, &self.thermal, &self.memory].into_iter().find_map(|a| a.note.clone());
        self.answer(note)
    }

    fn answer(&self, note: Option<Note>) -> Answer {
        // On RTX 30 cards NVAPI gives what the card has: nothing is missing.
        let note = note.filter(|_| self.chips != Chips::Ampere);
        Answer { temps: self.last.clone(), note }
    }

    fn thermal_due(&self, now: Instant) -> bool {
        self.chips == Chips::Blackwell && self.thermal.due(now)
    }

    /// One reading, opening the module first if need be.
    fn take(&mut self, now: Instant) -> Temps {
        let mut temps = Temps::default();
        if !(self.thermal_due(now) || self.memory.due(now)) {
            return temps;
        }
        if self.session.is_none() {
            if !self.opening.due(now) {
                return temps;
            }
            match self.platform.open_module(MODULE_FILE) {
                Ok(exec) => {
                    if !std::mem::replace(&mut self.said, true) {
                        tracing::info!("{LOG}: reading {} ({})", self.chips.what(), self.name);
                    }
                    self.session = Some(exec);
                    self.opening.worked();
                }
                Err(e) => {
                    let (note, again) = open_failure(&e, self.chips.what());
                    self.opening.failed(now, note, again);
                    self.said = false;
                    return temps;
                }
            }
        }
        let Some(exec) = self.session.as_mut() else {
            return temps;
        };
        let input = [u64::from(self.at.bus), u64::from(self.at.device), u64::from(self.at.function)];
        let mut answered = false;
        let mut call = |function: &str, out: &mut [u64], attempt: &mut Attempt, what: &str| {
            if !attempt.due(now) {
                return None;
            }
            match exec.execute(function, &input, out) {
                Ok(written) => {
                    answered = true;
                    attempt.worked();
                    Some(written.min(out.len()))
                }
                Err(hr) => {
                    // Tried again even so: a card that is off the bus for a moment (a
                    // driver update, a laptop's sleeping card) is refused the same way.
                    let message = if hr as u32 == E_NOT_SUPPORTED {
                        format!("PawnIO's Nvidia module doesn't take this card, so Candela can't read {what}.")
                    } else {
                        format!("reading {what} through PawnIO failed (0x{hr:08X})")
                    };
                    attempt.failed(now, Note { why: Why::Failed, message }, true);
                    None
                }
            }
        };
        if self.chips == Chips::Blackwell {
            let mut out = [0u64; THERMAL_OUT];
            if let Some(n) = call(FN_THERMAL, &mut out, &mut self.thermal, "its hot spot") {
                temps.hotspot_c = hotspot(&out[..n]);
                if temps.hotspot_c.is_none() {
                    self.thermal.note = Some(Note::nothing("The graphics card gave no hot spot temperature."));
                }
            }
        }
        let mut out = [0u64; MEMORY_OUT];
        if let Some(n) = call(FN_MEMORY, &mut out, &mut self.memory, "its memory temperatures") {
            temps.memory = memory(&out[..n]);
            if temps.memory.is_empty() {
                self.memory.note = Some(Note::nothing("The graphics card gave no memory temperature."));
            }
        }
        if !answered {
            // Nothing works any more: with the next attempt, if there is one, PawnIO is
            // opened afresh.
            self.session = None;
        }
        temps
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A card's one reader, for everyone who wants its temperatures. The handle closes
/// when the last of them lets go of it.
pub struct Card<P: Platform>(Mutex<Reader<P>>);

impl<P: Platform> Card<P> {
    /// The card's temperatures now: a reading of its own at most once a second, else
    /// the last one.
    pub fn read(&self) -> Answer {
        self.read_at(Instant::now())
    }

    fn read_at(&self, now: Instant) -> Answer {
        lock(&self.0).read(now)
    }
}

/// The cards being read.
struct Cards<P: Platform>(Mutex<Vec<(Location, Weak<Card<P>>)>>);

impl<P: Platform> Cards<P> {
    const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    /// The reader of the card at `at`, or `None` when the module has nothing for it.
    /// Opens nothing yet.
    fn card(&self, at: Location, name: &str, platform: P, paused: &'static AtomicBool) -> Option<Arc<Card<P>>> {
        let chips = Chips::of(name)?;
        let mut cards = lock(&self.0);
        cards.retain(|(_, card)| card.strong_count() > 0);
        if let Some(card) = cards.iter().find(|(l, _)| *l == at).and_then(|(_, card)| card.upgrade()) {
            return Some(card);
        }
        let card = Arc::new(Card(Mutex::new(Reader::new(platform, at, chips, name, paused))));
        cards.push((at, Arc::downgrade(&card)));
        Some(card)
    }

    /// Closes every handle while PawnIO must not be used.
    fn let_go(&self) {
        // Taken out first: a reader isn't waited for with the list held.
        let cards: Vec<Arc<Card<P>>> = lock(&self.0).iter().filter_map(|(_, c)| c.upgrade()).collect();
        for card in cards {
            lock(&card.0).let_go();
        }
    }
}

/// Keeps this file away from PawnIO (`true`) or lets it back, with every other reader
/// that goes by [`KERNEL_PAUSED`]; the handles held here close before it returns.
/// Returns whether it was paused before.
pub fn pause(paused: bool) -> bool {
    let before = KERNEL_PAUSED.swap(paused, Ordering::SeqCst);
    #[cfg(windows)]
    if paused {
        win::CARDS.let_go();
    }
    before
}

#[cfg(windows)]
pub use win::{ThisCard, card};

#[cfg(windows)]
mod win {
    use super::*;
    use crate::pawnio::{self, Executor};

    /// PawnIO's driver, with the module blob next to `candela.exe`.
    pub struct System;

    impl Platform for System {
        type Exec = Executor;
        fn open_module(&mut self, file: &str) -> Result<Executor, OpenError> {
            pawnio::open_module(&pawnio::exe_dir().unwrap_or_default(), file)
        }
    }

    pub(super) static CARDS: Cards<System> = Cards::new();

    pub type ThisCard = Card<System>;

    /// The reader of this PC's NVIDIA card at `at`, called `name` by NVML; `None` when
    /// the module has nothing for it.
    pub fn card(at: Location, name: &str) -> Option<Arc<ThisCard>> {
        CARDS.card(at, name, System, &KERNEL_PAUSED)
    }
}

#[cfg(all(test, windows))]
mod measuring;
#[cfg(test)]
mod tests;

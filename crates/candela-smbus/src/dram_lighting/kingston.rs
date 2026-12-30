//! What Kingston FURY sticks need besides the other sticks' ways (2.4, 7.3): the
//! kit's pace (one stick at a time, at most one frame a second for the whole
//! kit, and a whole second since each stick's own last bracket), reads tried
//! three times, writes tried five times with 15 ms after each, the sticks a write
//! failed at, the ends owed, the time the hand-back at a stop may take, the mark
//! that another lighting program was seen, and the moment the service stops. The
//! HyperX chip needs none of it (2.5.4) but the writes it is owed, the stop's time
//! and those marks.

use super::gate::{Port, Starts};
use super::protocol as p;
use super::sticks::{LeftAlone, OwnStates};
use crate::bus::HoldError;
use candela_core::DeviceError;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Tries per identity or state read, `WAIT` apart (7.1.5, question 42).
pub(crate) const READ_TRIES: usize = 3;
/// Tries per write (7.3); the pause before try n + 1 is 3 × n × 10 ms.
pub(crate) const WRITE_TRIES: u32 = 5;
/// After every write, and between the tries of a read (2.4.5).
pub(crate) const WAIT: Duration = Duration::from_millis(15);
/// The least time between two of the kit's frames, and since a stick's own last
/// bracket (2.4.5, 7.3).
pub(crate) const KIT_GAP: Duration = Duration::from_secs(1);
/// What the kit's hand-back may take, from the moment the service began its stop
/// ([`Ending`]), or for a pause from the round's first stop call on: no begin, and
/// no write inside a bracket, starts later. The service waits [`STOP_WAIT`] for
/// its device workers to stop, then exits.
pub(crate) const BACK_BUDGET: Duration = Duration::from_secs(4);
/// No try after a write's first starts later than this after the same moment. At
/// the service's stop no first try does either ([`Kit::too_late`]), but the
/// closing one of what the same stop call opened ([`FirstTry::Closing`]).
pub(crate) const LAST_TRY: Duration = Duration::from_millis(4500);
/// The service's wait for its device workers to stop (the daemon's
/// `Timing::stop_wait`, which a test of the daemon holds equal to it, from the
/// moment it closes their mailboxes): a pause's stop call this long after its
/// round's first starts a round of its own.
pub const STOP_WAIT: Duration = Duration::from_secs(5);
/// At a stop, the pause before a hold that missed the SMBus lock is tried again.
pub(crate) const LOCK_PAUSE: Duration = Duration::from_millis(30);
/// Why no frame begins once the service stops ([`Kit::frame`]).
pub(crate) const SERVICE_STOPS: &str = "Candela is stopping and hands the memory sticks back; no frame begins";
/// Why no frame begins while a stick of the kit is being stopped.
pub(crate) const STICK_STOPS: &str = "a stick of the kit is being stopped; no frame begins meanwhile";
// The shared bus gives every job one limit (`bus::DEFAULT_TIMEOUT`); no caller can give a stop's job less.
/// The longest transfer the checks below reckon with, one hold's. They reckon too
/// with no other hold waiting ahead on the memory bus's thread: at a stop one
/// stick of the kit uses the bus at a time ([`Kit::reads_turn`]), once the service
/// stops no frame or take of a Kingston stick or the HyperX chip starts a hold,
/// and no other device shares the thread with a Kingston kit or the HyperX chip
/// (they are looked for only where every filled slot names Kingston alone).
pub(crate) const TRANSFER: Duration = Duration::from_millis(200);
/// The longest one try takes as the checks below reckon: PawnIO's wait for the
/// SMBus mutex, then the transfer.
pub(crate) const HOLD: Duration = crate::sysmutex::LOCK_TIMEOUT.saturating_add(TRANSFER);
// The latest try of a write inside a bracket starts before BACK_BUDGET (a failed try
// pauses only when the next one starts before then, [`write`]); it takes up to HOLD,
// then WAIT after a write that went out, or a missed lock LOCK_TIMEOUT and then
// LOCK_PAUSE: the end's first try starts before LAST_TRY. The HyperX chip's writes
// keep to BACK_BUDGET less one HOLD: the first write of its closing pair, whose
// tries start only while one HOLD and WAIT are left before LAST_TRY
// ([`FirstTry::OpensPair`]), still has its try then, and the second write starts
// before LAST_TRY. When a hold takes longer than HOLD, the end of a bracket the stop
// call began, or the second write of a pair it began, is tried once all the same
// ([`FirstTry::Closing`]): that try can then outlast the service's wait. It can also
// when every hold keeps to HOLD: after an SMBus mutex that came abandoned in a
// hand-back the identity is read again before that try (`identify_for_end`), its
// reads may start until LAST_TRY, so the closing try can start as late as
// LAST_TRY + HOLD (about 4.95 s) and still be under way when the wait is over.
const _: () = {
    let lock = crate::sysmutex::LOCK_TIMEOUT.as_millis();
    let (hold, wait) = (HOLD.as_millis(), WAIT.as_millis());
    assert!(lock + LOCK_PAUSE.as_millis() <= hold + wait);
    assert!(BACK_BUDGET.as_millis() + hold + wait <= LAST_TRY.as_millis());
    // The HyperX chip's last write before its pair starts before BACK_BUDGET less
    // one HOLD and is over within HOLD and WAIT: the pair's first try is in time.
    assert!(BACK_BUDGET.as_millis() + wait + hold + wait <= LAST_TRY.as_millis());
    // The last try starts before LAST_TRY: it is over before the service's wait is.
    assert!(LAST_TRY.as_millis() + hold + wait <= STOP_WAIT.as_millis());
};

/// A Kingston stick's own state (section 10), read when Candela first takes it:
/// what the hand-back restores (2.4.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KingstonOwn {
    /// Register 0x09, as the gate kept it ([`super::gate::Session::keep_start`]).
    pub effect: u8,
    /// Register 0x20.
    pub brightness: u8,
    /// The colours from 0x50 on (red, green, blue per LED), read only when the
    /// effect was 0x10 or 0x13: another program's per-LED colours.
    pub colors: Option<Vec<[u8; 3]>>,
}

/// The driver's clock: the real one, or one a test moves.
pub(crate) trait Clock: Send + Sync {
    fn now(&self) -> Instant;
    fn sleep(&self, wait: Duration);
}

/// The real clock.
pub(crate) struct Real;

impl Clock for Real {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, wait: Duration) {
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
    }
}

/// The kit's frames and each stick's last bracket. Each stick is in a round at
/// most once, and a round starts at least the gap after the last one (7.3: at
/// most one frame a second for the whole kit); a stick also waits the gap since
/// the end of its own last bracket.
#[derive(Debug, Default)]
pub(crate) struct Round {
    started: Option<Instant>,
    sticks: BTreeSet<u8>,
    /// When each stick's last bracket ended.
    ended: BTreeMap<u8, Instant>,
}

impl Round {
    /// How long the stick at `addr` waits at `now` before its next frame, if it
    /// waits: when it is in the current round already, until the next may start,
    /// and in any case until `gap` after its own last bracket.
    pub(crate) fn wait_for(&self, addr: u8, now: Instant, gap: Duration) -> Option<Duration> {
        let round = self.started.filter(|_| self.sticks.contains(&addr)).map(|start| start + gap);
        let next = round.into_iter().chain(self.own_next(addr, gap)).max()?;
        (now < next).then(|| next - now)
    }

    /// When the stick at `addr` may begin again by its own last bracket alone.
    fn own_next(&self, addr: u8, gap: Duration) -> Option<Instant> {
        self.ended.get(&addr).map(|end| *end + gap)
    }

    /// The stick at `addr` sends a frame at `now`: in the current round, or in a
    /// new one once `gap` has passed.
    pub(crate) fn enter(&mut self, addr: u8, now: Instant, gap: Duration) {
        if self.started.is_none_or(|start| now >= start + gap) {
            self.started = Some(now);
            self.sticks.clear();
        }
        self.sticks.insert(addr);
    }

    /// The stick at `addr` ended a bracket (or sent an end) at `now`.
    pub(crate) fn ended(&mut self, addr: u8, now: Instant) {
        self.ended.insert(addr, now);
    }
}

/// One stick's turn on the kit: no other stick of the kit sends while it lasts.
/// Its end counts as the end of the stick's last bracket (`addr`); a stop's
/// reads' turn ([`Kit::reads_turn`]) is no bracket and counts nothing.
pub(crate) struct Turn<'a> {
    round: MutexGuard<'a, Round>,
    addr: Option<u8>,
    clock: &'a dyn Clock,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        if let Some(addr) = self.addr {
            let now = self.clock.now();
            self.round.ended(addr, now);
        }
    }
}

/// Writes owed to a stick, by address, in order: a Kingston bracket's end
/// (0x08 = 0x44), or what is left of the HyperX chip's closing pair. Kept over
/// searches like the own states, so a stick opened again sends them before
/// anything else (7.3, 7.4, question 43).
#[derive(Clone, Default)]
pub(crate) struct Owed(Arc<Mutex<OwedWrites>>);

/// [`Owed`]'s writes: register and value, by address.
type OwedWrites = BTreeMap<u8, Vec<(u8, u8)>>;

impl Owed {
    fn all(&self) -> MutexGuard<'_, OwedWrites> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn get(&self, addr: u8) -> Vec<(u8, u8)> {
        self.all().get(&addr).cloned().unwrap_or_default()
    }

    /// `writes` are owed at `addr` now (none: nothing is).
    pub(crate) fn set(&self, addr: u8, writes: &[(u8, u8)]) {
        if writes.is_empty() {
            self.all().remove(&addr);
        } else {
            self.all().insert(addr, writes.to_vec());
        }
    }

    pub(crate) fn clear(&self, addr: u8) {
        self.all().remove(&addr);
    }
}

/// Failed tries of each stick's writes since the last write there that got its
/// reply (7.3), or since the start of a bracket's own end. A missed SMBus lock
/// clears nothing, nor does an owed end sent later, so five real failures still
/// give a stick up however the misses fall between them.
#[derive(Clone, Default)]
pub(crate) struct Fails(Arc<Mutex<BTreeMap<u8, u32>>>);

impl Fails {
    fn all(&self) -> MutexGuard<'_, BTreeMap<u8, u32>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One more at `addr`: how many there are now.
    pub(crate) fn add(&self, addr: u8) -> u32 {
        let mut all = self.all();
        let n = all.entry(addr).or_default();
        *n += 1;
        *n
    }

    pub(crate) fn clear(&self, addr: u8) {
        self.all().remove(&addr);
    }

    /// A new search: every stick found again starts with none.
    pub(crate) fn clear_all(&self) {
        self.all().clear();
    }
}

/// The moment the service began the stop it ends with ([`super::service_stops`]),
/// for every stick of the kit: no frame begins from then on, one under way ends
/// early with its end, and the hand-backs' times count from it. Set once and
/// never moved; a search that starts once the service's wait is over takes it
/// away (the service lives on).
#[derive(Clone, Default)]
pub(crate) struct Ending(Arc<Mutex<Option<Instant>>>);

impl Ending {
    fn lock(&self) -> MutexGuard<'_, Option<Instant>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The service began its stop at `at` (a later call keeps the first moment).
    pub(crate) fn set(&self, at: Instant) {
        self.lock().get_or_insert(at);
    }

    pub(crate) fn get(&self) -> Option<Instant> {
        *self.lock()
    }

    /// At a search, `now`: a mark older than the service's wait belongs to a stop
    /// that is over.
    pub(crate) fn search_at(&self, now: Instant) {
        let mut at = self.lock();
        if at.is_some_and(|at| now >= at + STOP_WAIT) {
            *at = None;
        }
    }
}

/// "A program that drives memory lighting runs", for the whole kit (12): set by
/// whichever stick saw one first, cleared by a look that finds none. Every stick
/// asks it before each begin, so none goes on sending until its own look.
#[derive(Clone, Default)]
pub(crate) struct Seen(Arc<Mutex<Option<String>>>);

impl Seen {
    fn lock(&self) -> MutexGuard<'_, Option<String>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What a look found: the programs, or none.
    pub(crate) fn looked(&self, clash: &[&str]) {
        *self.lock() = (!clash.is_empty()).then(|| clash.join(", "));
    }

    pub(crate) fn get(&self) -> Option<String> {
        self.lock().clone()
    }
}

/// The kit's stop round of a pause (or of any stop but the service's): from the
/// first stop call that had something to send until a frame of the kit begins
/// with no stop under way, or until a stop call comes [`STOP_WAIT`] after it;
/// stop calls under way; and the measured time per write that says whether a
/// stick's bracket still fits. The service's stop keeps to its own moment
/// ([`Ending`]), which none of this moves.
#[derive(Debug, Default)]
struct Back {
    /// The pause round's first stop call.
    first: Option<Instant>,
    /// Stop calls under way: no stick of the kit begins a frame meanwhile.
    busy: usize,
    /// Stop calls of Kingston sticks with an end owed, until it is sent or given
    /// up: no hand-back bracket of the kit begins meanwhile ([`Kit::end_first`]).
    ends: usize,
    /// The time per write of the last bracket that ended, at least [`Kit::wait`].
    pace: Duration,
}

/// The times a stop call keeps to, from the service's moment ([`Ending`]) or its
/// pause round's first stop call.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StopTimes {
    /// No begin and no write inside a bracket starts later ([`BACK_BUDGET`]).
    pub back: Instant,
    /// No try starts later ([`LAST_TRY`]), but a write's first at a pause, and the
    /// one closing try of what the stop call opened ([`FirstTry::Closing`]).
    pub last: Instant,
}

impl StopTimes {
    /// [`StopTimes::back`] for the HyperX chip's writes: one [`HOLD`] earlier, so
    /// that both writes of its closing pair start before [`StopTimes::last`].
    pub(crate) fn hyperx_back(&self) -> Instant {
        self.back.checked_sub(HOLD).unwrap_or(self.back)
    }
}

/// A stop call under way: while one lives, no stick of the kit begins a frame
/// ([`Kit::frame`]).
pub(crate) struct Stopping<'a> {
    kit: &'a Kit,
    pub times: StopTimes,
}

impl Drop for Stopping<'_> {
    fn drop(&mut self) {
        let mut back = self.kit.back();
        back.busy = back.busy.saturating_sub(1);
    }
}

/// A stop call of a Kingston stick with an end owed, until the end is sent or
/// given up ([`Kit::end_first`]).
pub(crate) struct EndFirst<'a>(&'a Kit);

impl Drop for EndFirst<'_> {
    fn drop(&mut self) {
        let mut back = self.0.back();
        back.ends = back.ends.saturating_sub(1);
    }
}

/// What the Kingston sticks of one run share (the service's life): the kit's
/// pace, the sticks given up until the next search, their own states, the start
/// effects the gate kept, what each stick is owed, their failed tries, the
/// hand-back's time, whether a lighting program was seen, and whether the
/// service stops.
#[derive(Clone)]
pub(crate) struct Kit {
    round: Arc<Mutex<Round>>,
    back: Arc<Mutex<Back>>,
    pub ending: Ending,
    pub clock: Arc<dyn Clock>,
    /// [`WAIT`], or none in the tests.
    pub wait: Duration,
    /// [`KIT_GAP`], or none in the tests.
    pub gap: Duration,
    /// Sticks a write failed at five times: nothing more until the next search.
    pub given_up: LeftAlone,
    pub own: OwnStates<KingstonOwn>,
    pub starts: Starts,
    pub owed: Owed,
    pub fails: Fails,
    pub seen: Seen,
}

impl Default for Kit {
    fn default() -> Self {
        Self::new(WAIT, KIT_GAP)
    }
}

impl Kit {
    pub(crate) fn new(wait: Duration, gap: Duration) -> Self {
        Self::with_clock(wait, gap, Arc::new(Real))
    }

    pub(crate) fn with_clock(wait: Duration, gap: Duration, clock: Arc<dyn Clock>) -> Self {
        Self {
            round: Arc::default(),
            back: Arc::default(),
            ending: Ending::default(),
            clock,
            wait,
            gap,
            given_up: LeftAlone::default(),
            own: OwnStates::default(),
            starts: Starts::default(),
            owed: Owed::default(),
            fails: Fails::default(),
            seen: Seen::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Round> {
        self.round.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn back(&self) -> MutexGuard<'_, Back> {
        self.back.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn turn<'a>(&'a self, round: MutexGuard<'a, Round>, addr: u8) -> Turn<'a> {
        Turn {
            round,
            addr: Some(addr),
            clock: self.clock.as_ref(),
        }
    }

    /// The stick at `addr` may send a frame (a begin, its writes, an end) while it
    /// holds what this returns: no other stick of the kit sends meanwhile, its
    /// round came, and the gap since its own last bracket passed. Waits as long as
    /// it takes, never holding the bus. Refused, with why: the service stops
    /// ([`Ending`]), a stick of the kit is being stopped, or a pause's stop round
    /// began while this one waited; no frame begins then, only hand-backs and
    /// owed ends go out. A frame that begins with no stop under way ends the
    /// pause's round.
    pub(crate) fn frame(&self, addr: u8) -> Result<Turn<'_>, &'static str> {
        let called = self.clock.now();
        loop {
            if self.ending.get().is_some() {
                return Err(SERVICE_STOPS);
            }
            let mut round = self.lock();
            let mut back = self.back();
            if back.busy > 0 || back.first.is_some_and(|first| first > called) {
                return Err(STICK_STOPS);
            }
            let now = self.clock.now();
            match round.wait_for(addr, now, self.gap) {
                Some(wait) => {
                    drop(back);
                    drop(round);
                    // A while at a time, to see a stop that begins meanwhile.
                    self.clock.sleep(wait.min(LOCK_PAUSE));
                }
                None => {
                    back.first = None;
                    drop(back);
                    round.enter(addr, now, self.gap);
                    return Ok(self.turn(round, addr));
                }
            }
        }
    }

    /// A frame of the HyperX chip, which waits for no round, begins: with no stop
    /// under way, a pause's stop round is over.
    pub(crate) fn framed(&self) {
        let mut back = self.back();
        if back.busy == 0 {
            back.first = None;
        }
    }

    /// One stick at a time, outside the rounds: an end alone, for a bracket an
    /// error left open.
    pub(crate) fn alone(&self, addr: u8) -> Turn<'_> {
        let round = self.lock();
        self.turn(round, addr)
    }

    /// A stop call that has something to send, before anything of it (the
    /// identity reads included): its times. When the service stops, from its
    /// moment ([`Ending`]), whatever else stops; otherwise from the first stop call
    /// of the pause's round, which lasts until a frame of the kit begins with no
    /// stop under way, or a call [`STOP_WAIT`] after its first starts a round of
    /// its own.
    pub(crate) fn stopping(&self) -> Stopping<'_> {
        let now = self.clock.now();
        let mut back = self.back();
        let first = match (self.ending.get(), back.first) {
            (Some(at), _) => at,
            (None, Some(first)) if now < first + STOP_WAIT => first,
            (None, _) => *back.first.insert(now),
        };
        back.busy += 1;
        Stopping {
            kit: self,
            times: StopTimes {
                back: first + BACK_BUDGET,
                last: first + LAST_TRY,
            },
        }
    }

    /// Once the service stops, no hold of the kit starts [`LAST_TRY`] after its
    /// moment or later, the first try of a write or read included, but the
    /// closing try of what a stop call opened ([`FirstTry::Closing`]): its wait is
    /// over soon after.
    pub(crate) fn too_late(&self) -> bool {
        self.ending.get().is_some_and(|at| self.clock.now() >= at + LAST_TRY)
    }

    /// How long a bracket of `writes` writes in all is reckoned to take: its
    /// writes times the pace measured last (at least [`Kit::wait`]), half as much
    /// again.
    pub(crate) fn need(&self, writes: usize) -> Duration {
        let pace = self.back().pace.max(self.wait);
        pace * u32::try_from(writes).unwrap_or(u32::MAX) * 3 / 2
    }

    /// A stop call of a Kingston stick that owes an end, from before its identity
    /// until the end is sent or given up: the kit's hand-back brackets wait for
    /// it ([`Kit::back_turn`]).
    pub(crate) fn end_first(&self) -> EndFirst<'_> {
        self.back().ends += 1;
        EndFirst(self)
    }

    /// The hand-back's turn for the stick at `addr`, whose bracket has `writes`
    /// writes in all, if it can end before `deadline` ([`Kit::need`]): it waits
    /// only for the rest of its own gap, not for a round, and for the ends the
    /// kit's stop calls owe ([`Kit::end_first`]), which go first. `None`: it
    /// doesn't fit, and nothing is sent.
    pub(crate) fn back_turn(&self, addr: u8, writes: usize, deadline: Instant) -> Option<Turn<'_>> {
        loop {
            let need = self.need(writes);
            let round = self.lock();
            let now = self.clock.now();
            let begin = round.own_next(addr, self.gap).filter(|next| *next > now).unwrap_or(now);
            if begin + need > deadline {
                return None;
            }
            let ends = self.back().ends;
            if begin == now && ends == 0 {
                return Some(self.turn(round, addr));
            }
            drop(round);
            self.clock.sleep(if ends > 0 { LOCK_PAUSE } else { begin - now });
        }
    }

    /// At a stop, the turn of what a stick reads before its bracket (its
    /// identity): no other stick of the kit uses the bus meanwhile, and it is no
    /// bracket, so no gap counts from it. A stick that owes no end (`owes`) waits
    /// for the ends the kit's stop calls owe ([`Kit::end_first`]), which go
    /// first, until `until`. `None`: the time ran out meanwhile.
    pub(crate) fn reads_turn(&self, owes: bool, until: Instant) -> Option<Turn<'_>> {
        loop {
            let round = self.lock();
            if owes || self.back().ends == 0 {
                return Some(Turn {
                    round,
                    addr: None,
                    clock: self.clock.as_ref(),
                });
            }
            drop(round);
            if self.clock.now() >= until {
                return None;
            }
            self.clock.sleep(LOCK_PAUSE);
        }
    }

    /// Tests: the stop calls whose owed end goes first ([`Kit::end_first`]).
    #[cfg(test)]
    pub(crate) fn ends(&self) -> usize {
        self.back().ends
    }

    /// Whether a try may start at `at`: before `until`, and before the service's
    /// [`LAST_TRY`] ([`Kit::too_late`]).
    fn starts_in_time(&self, at: Instant, until: Option<Instant>) -> bool {
        until.is_none_or(|t| at < t) && self.ending.get().is_none_or(|e| at < e + LAST_TRY)
    }

    /// A bracket of `writes` writes, begun at `began`, ended now: its pace.
    pub(crate) fn paced(&self, began: Instant, writes: usize) {
        if let Ok(n) = u32::try_from(writes)
            && n > 0
        {
            let took = self.clock.now().saturating_duration_since(began);
            self.back().pace = took / n;
        }
    }
}

/// One of Kingston's words, its value (the high byte, 4.2): up to [`READ_TRIES`]
/// tries `wait` apart, tried again only after a failed read or 0xFFFF. `None`:
/// it couldn't be read, or no try may start any more (`late`: at a stop once the
/// service's time is over, [`Kit::too_late`]; in a take once the service stops).
pub(crate) fn read(port: &Port, addr: u8, cmd: u8, kit: &Kit, late: &dyn Fn() -> bool) -> Option<u8> {
    for attempt in 0..READ_TRIES {
        if attempt > 0 {
            kit.clock.sleep(kit.wait);
        }
        if late() {
            return None;
        }
        match port.one(p::read_word(addr, cmd)).and_then(|r| r.into_word()) {
            Ok(word) => {
                if let Some(value) = p::kingston_value(word) {
                    return Some(value);
                }
            }
            // Refused by the gate, or the bus is gone: another try changes nothing.
            Err(DeviceError::Protocol(_) | DeviceError::Disconnected) => return None,
            Err(_) => {}
        }
    }
    None
}

/// What Kingston's identity reads said at one address (7.1.5, question 42).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Identity {
    /// A word couldn't be read in three tries.
    Unread,
    /// A word answered, but not with its letter of F U R Y.
    NotFury,
    /// F U R Y, then this model byte (supported or not: [`p::kingston_model`]).
    Fury(u8),
}

/// The five identity words (0x01-0x04, then the model at 0x06), reads only, each
/// try while `late` says no ([`read`]).
pub(crate) fn identity(port: &Port, addr: u8, kit: &Kit, late: &dyn Fn() -> bool) -> Identity {
    for (cmd, letter) in p::KINGSTON_IDENTITY {
        match read(port, addr, cmd, kit, late) {
            None => return Identity::Unread,
            Some(v) if v == letter => {}
            Some(_) => return Identity::NotFury,
        }
    }
    match read(port, addr, p::KINGSTON_MODEL, kit, late) {
        None => Identity::Unread,
        Some(model) => Identity::Fury(model),
    }
}

/// Why a write to a Kingston stick or the HyperX chip didn't go out, and whether
/// a try of it may still have reached the chip (`sent`).
#[derive(Debug)]
pub(crate) enum WriteError {
    /// [`WRITE_TRIES`] tries in a row without a reply: the Kingston stick is
    /// given up (7.3).
    Failed(DeviceError),
    /// Refused by the gate, the SMBus mutex came abandoned, the bus is gone, or
    /// the hold never reached the bus (a paused memory bus): not tried again, and
    /// not the stick's doing. `sent`: that try, or one before it, may have
    /// reached the chip, or it met an abandoned mutex (see [`write`]).
    Stopped { e: DeviceError, sent: bool },
    /// Not sent now, and not the stick's doing: another program kept the SMBus
    /// lock (in a frame, after one try; at a stop, until the time ran out), or
    /// the time ran out between tries. `sent`: a try before failed after it may
    /// have reached the chip. `kept`: a try missed the SMBus lock.
    Busy { sent: bool, kept: bool },
}

impl WriteError {
    /// Whether the write may have reached the chip: a try of it was sent, with
    /// or without a reply. Only missed locks and refusals by the gate sent
    /// nothing.
    pub(crate) fn went_out(&self) -> bool {
        match self {
            WriteError::Failed(_) => true,
            WriteError::Stopped { sent, .. } | WriteError::Busy { sent, .. } => *sent,
        }
    }

    /// At a stop, why the time ran out: every try missed the SMBus lock, which
    /// another program kept; otherwise the time Candela has to stop ran out
    /// (after failed tries, or before any).
    pub(crate) fn lock_kept(&self) -> bool {
        matches!(self, WriteError::Busy { sent: false, kept: true })
    }

    /// Refused by the gate, and nothing of the write went out.
    pub(crate) fn refused(&self) -> bool {
        matches!(self, WriteError::Stopped { e: DeviceError::Protocol(_), sent: false })
    }

    pub(crate) fn into_error(self) -> DeviceError {
        match self {
            WriteError::Failed(e) | WriteError::Stopped { e, .. } => e,
            WriteError::Busy { .. } => DeviceError::Timeout,
        }
    }
}

/// How the first try of a write keeps to the times ([`write`], [`write_hyperx`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FirstTry {
    /// It goes, unless the service's time is over ([`Kit::too_late`]).
    Usual,
    /// It goes even then: at a stop, the end of a bracket this stop call began, or
    /// the second write of a HyperX closing pair whose first it sent. One try:
    /// no other starts once the time is over.
    Closing,
    /// The first write of the HyperX closing pair, its second still to come: no
    /// try of it starts, the first included, unless one [`HOLD`] and [`WAIT`] are
    /// left before `until` and the service's [`LAST_TRY`], so the second starts
    /// in time; otherwise neither is sent.
    OpensPair,
}

impl FirstTry {
    /// Whether a try may start now: `first`, the write's first.
    fn starts(self, kit: &Kit, until: Option<Instant>, first: bool) -> bool {
        let now = kit.clock.now();
        match self {
            FirstTry::OpensPair => kit.starts_in_time(now + HOLD + WAIT, until),
            FirstTry::Closing if first => true,
            _ => (first || until.is_none_or(|t| now < t)) && !kit.too_late(),
        }
    }
}

/// One register write: tried again after a failure with OpenRGB's growing pause
/// (3 × n × 10 ms before try n + 1), then the kit's wait (7.3). Each try is one
/// hold of the bus; a bracket is never held under the mutex as a whole. The
/// stick's failed tries count until a write there gets its reply ([`Fails`]):
/// the [`WRITE_TRIES`]th gives it up; a bracket's own end starts with none
/// (`MemoryStick::kingston_bracket`), an owed end sent later and a given-up
/// stick's go on counting. A hold that never got the lock isn't a try: in a frame (`until`
/// none) the write stops there ([`WriteError::Busy`]); at a stop it is tried
/// again, [`LOCK_PAUSE`] later, until `until`. Nor is a hold that never reached
/// the bus (a paused memory bus, PawnIO that couldn't be opened again): the
/// write stops there, nothing sent. The first try goes (unless the service's
/// time is over, [`Kit::too_late`]; see [`FirstTry`]); none after it starts at
/// or after `until`, and a failed try pauses only when the next one can start
/// before then. Whether a try may have reached the chip is kept for the error:
/// a try that failed after it was sent; and one that met an abandoned SMBus
/// mutex, which sent nothing, but the bus's state isn't known then, so a begin
/// there gets its end too (7.5).
pub(crate) fn write(
    port: &Port,
    addr: u8,
    reg: u8,
    value: u8,
    kit: &Kit,
    until: Option<Instant>,
    first_try: FirstTry,
) -> Result<(), WriteError> {
    let mut failed = 0u64;
    let mut sent = false;
    let mut kept = false;
    let mut first = true;
    loop {
        if !first_try.starts(kit, until, std::mem::take(&mut first)) {
            return Err(WriteError::Busy { sent, kept });
        }
        let abandons = port.session().abandons();
        match port.hold(vec![p::write_plain(addr, reg, value)]) {
            Ok(_) => {
                kit.fails.clear(addr);
                kit.clock.sleep(kit.wait);
                return Ok(());
            }
            Err(HoldError::LockMissed) => {
                kept = true;
                if until.is_none() {
                    return Err(WriteError::Busy { sent, kept });
                }
                kit.clock.sleep(LOCK_PAUSE);
            }
            // Nothing reached the bus: not a try, and nothing sent.
            Err(HoldError::NotRun(e)) => return Err(WriteError::Stopped { e, sent }),
            Err(HoldError::Failed(e @ (DeviceError::Protocol(_) | DeviceError::Unsupported(_)))) => {
                let abandoned = port.session().abandons() != abandons;
                return Err(WriteError::Stopped { e, sent: sent || abandoned });
            }
            Err(HoldError::Failed(e @ DeviceError::Disconnected)) => {
                // The bus lost it: not tried again now. For a stick given up, whose
                // end is all it gets, it is one of that end's five tries in all.
                if kit.given_up.has(addr) && kit.fails.add(addr) >= WRITE_TRIES {
                    kit.fails.clear(addr);
                    return Err(WriteError::Failed(e));
                }
                return Err(WriteError::Stopped { e, sent: true });
            }
            Err(HoldError::Failed(e)) => {
                if kit.fails.add(addr) >= WRITE_TRIES {
                    kit.fails.clear(addr);
                    return Err(WriteError::Failed(e));
                }
                sent = true;
                failed += 1;
                let pause = if kit.wait.is_zero() { Duration::ZERO } else { Duration::from_millis(30 * failed) };
                if !kit.starts_in_time(kit.clock.now() + pause, until) {
                    return Err(WriteError::Busy { sent, kept });
                }
                kit.clock.sleep(pause);
            }
        }
    }
}

/// One write to the HyperX chip at `addr` (2.5.4): one hold, no tries again
/// after a failure. At a stop a hold that missed the SMBus lock is tried again,
/// as [`write`] does, until `until`; a hold that never reached the bus sent
/// nothing. The first try as [`FirstTry`] says.
pub(crate) fn write_hyperx(
    port: &Port,
    addr: u8,
    reg: u8,
    value: u8,
    kit: &Kit,
    until: Option<Instant>,
    first_try: FirstTry,
) -> Result<(), WriteError> {
    let mut first = true;
    let mut kept = false;
    loop {
        if !first_try.starts(kit, until, std::mem::take(&mut first)) {
            return Err(WriteError::Busy { sent: false, kept });
        }
        let abandons = port.session().abandons();
        match port.hold(vec![p::write_plain(addr, reg, value)]) {
            Ok(_) => return Ok(()),
            Err(HoldError::LockMissed) if until.is_some() => {
                kept = true;
                kit.clock.sleep(LOCK_PAUSE);
            }
            Err(HoldError::LockMissed) => return Err(WriteError::Busy { sent: false, kept: true }),
            Err(HoldError::NotRun(e)) => return Err(WriteError::Stopped { e, sent: false }),
            Err(HoldError::Failed(e @ (DeviceError::Protocol(_) | DeviceError::Unsupported(_)))) => {
                let sent = port.session().abandons() != abandons;
                return Err(WriteError::Stopped { e, sent });
            }
            Err(HoldError::Failed(e)) => return Err(WriteError::Stopped { e, sent: true }),
        }
    }
}

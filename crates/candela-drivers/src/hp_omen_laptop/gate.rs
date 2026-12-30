//! The one way to the BIOS method: what Candela asks ([`Ask`]), the one function that
//! builds the call's input from it ([`input`]), and the gate right before the call
//! ([`gate`]), which lets through only the four calls of section 6 that Candela makes.
//!
//! The same method carries the laptop's fan, power-limit and graphics-mode commands
//! (section 11), so the command and the query type are constants of this module: no
//! function takes either from outside, a [`Call`] can only be made here, and the BIOS
//! (the WMI call on Windows, a test's stand-in) is reached only through [`Gated`],
//! which puts every call through [`gate`] first and hands the BIOS a one-shot
//! [`Pass`] for it.
//!
//! What the openings of the keyboard share is kept once for the process ([`Process`]):
//! the time of the last table write (one a second, whoever wrote it), whether the last
//! call at the BIOS was a table read and by which opening, one call out at a time, and
//! the mark that ends the keyboard's use after a call that failed or didn't answer.

// The BIOS is called on Windows only; elsewhere the calls are built and checked in
// the tests, and the Linux module's files use the clock, the pace and the mark alone.
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

/// The BIOS's default command and its keyboard command (section 3.2).
const DEFAULT: u32 = 0x20008;
const KEYBOARD: u32 = 0x20009;

/// The query types Candela uses (section 4.2): of the keyboard command, whether the
/// keyboard has a light, the colour table read and written; of the default command,
/// the keyboard's type.
const SUPPORT: u32 = 0x01;
const READ_TABLE: u32 = 0x02;
const WRITE_TABLE: u32 = 0x03;
const KEYBOARD_TYPE: u32 = 0x2B;

/// The colour table's size (section 4.2).
pub(super) const TABLE: usize = 128;
/// The colour bytes in the table: three for each of the four zones, from byte 25.
pub(super) const COLOURS: std::ops::Range<usize> = 25..37;
/// The table's byte 0 on a four-zone keyboard (sections 2.2 and 4.2).
pub(super) const FOUR_ZONES: u8 = 0x03;

/// The least time between two table writes: each may be stored (sections 8 and 11).
pub(super) const EVERY: Duration = Duration::from_secs(1);

/// How long one call may take from the moment it goes out, and, apart from that, how
/// long it may wait for the call before it; also the whole look's time (the
/// description gives none: the lead's choice).
pub(super) const DEADLINE: Duration = Duration::from_secs(10);
/// Why Candela uses the keyboard no more after a call that didn't come back in time.
pub(super) const DIDNT_ANSWER: &str = "the BIOS didn't answer";
/// Why, when a look finds a call still out (never two WMI calls at once, section 8).
pub(super) const STILL_OUT: &str = "a call to the BIOS is still out";
/// Why, when a call's thread ended without handing over an answer (it panicked).
pub(super) const ENDED_WITHOUT: &str = "the call ended without an answer";

/// The class's five methods, by how many bytes their answer has (section 3.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Method {
    Int0,
    Int4,
    Int128,
    /// Never called: no query Candela makes answers with this many bytes. Named so
    /// that the gate's tests try them too.
    #[allow(dead_code)]
    Int1024,
    #[allow(dead_code)]
    Int4096,
}

impl Method {
    /// Its name in the class.
    pub(super) fn name(self) -> &'static str {
        match self {
            Method::Int0 => "hpqbiosint0",
            Method::Int4 => "hpqbiosint4",
            Method::Int128 => "hpqbiosint128",
            Method::Int1024 => "hpqbiosint1024",
            Method::Int4096 => "hpqbiosint4096",
        }
    }

    /// How many bytes its answer has.
    pub(super) fn answer_len(self) -> usize {
        match self {
            Method::Int0 => 0,
            Method::Int4 => 4,
            Method::Int128 => 128,
            Method::Int1024 => 1024,
            Method::Int4096 => 4096,
        }
    }
}

/// What Candela asks the BIOS: these four, and nothing else.
pub(super) enum Ask {
    /// Whether the keyboard has a light (keyboard command, query 01).
    Support,
    /// The keyboard's type (default command, query 2B).
    KeyboardType,
    /// The colour table (keyboard command, query 02).
    ReadTable,
    /// The colour table written back (keyboard command, query 03).
    WriteTable(Box<[u8; TABLE]>),
}

/// One call of the BIOS method: which of its methods, and the input's command, query
/// type and data (its `size` is the data's length; the signature is the BIOS's fixed
/// key, added in the call's form, `form.rs`). Made only by [`input`] (and this
/// module's tests); everyone else may only read it.
pub(super) struct Call {
    method: Method,
    command: u32,
    query: u32,
    data: Vec<u8>,
}

impl Call {
    pub(super) fn method(&self) -> Method {
        self.method
    }

    pub(super) fn command(&self) -> u32 {
        self.command
    }

    pub(super) fn query(&self) -> u32 {
        self.query
    }

    pub(super) fn data(&self) -> &[u8] {
        &self.data
    }

    fn writes(&self) -> bool {
        (self.command, self.query) == (KEYBOARD, WRITE_TABLE)
    }

    fn reads_table(&self) -> bool {
        (self.command, self.query) == (KEYBOARD, READ_TABLE)
    }
}

/// The input of the call for `ask` (sections 3.2 and 4.2): reads send no data (as in
/// golden packet 5), each by the method whose answer fits it; the write goes by the
/// method without an answer.
fn input(ask: Ask) -> Call {
    let read = |method, command, query| Call { method, command, query, data: Vec::new() };
    match ask {
        Ask::Support => read(Method::Int4, KEYBOARD, SUPPORT),
        Ask::KeyboardType => read(Method::Int4, DEFAULT, KEYBOARD_TYPE),
        Ask::ReadTable => read(Method::Int128, KEYBOARD, READ_TABLE),
        Ask::WriteTable(table) => Call {
            method: Method::Int0,
            command: KEYBOARD,
            query: WRITE_TABLE,
            data: table.to_vec(),
        },
    }
}

/// A call the gate let through, to be made once. Only [`Gated::send`] makes one, right
/// after [`gate`] said yes; it has no `Clone` and no constructor outside this module,
/// and [`Bios::call`] takes it by value, so the same passed call can't be made twice.
pub(super) struct Pass(Call);

impl Pass {
    /// The call it lets out.
    pub(super) fn call(&self) -> &Call {
        &self.0
    }
}

/// The gate: the four calls of section 6 that Candela makes, exactly as [`input`]
/// builds them, and nothing else. The three reads go by the method whose answer fits
/// and send no data. The write goes by the method without an answer, right after a
/// read of the table by the same opening (`read`: what that read gave; any other call
/// in between, by any opening, takes it away), with the 128 bytes read, of which only
/// the colours (bytes 25–36) may differ, on a four-zone table (byte 0 = 03), and never
/// sooner than a second after the last write of any opening (`since_write`). Every
/// other command and query type of the method is refused: fans, power limits,
/// graphics mode, the animation table, the light's state (section 11).
pub(super) fn gate(call: &Call, read: Option<&[u8; TABLE]>, since_write: Option<Duration>) -> Result<(), String> {
    let reads = |method: Method| {
        if call.method == method && call.data.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "query {:#04x} goes by {} with no data, not by {} with {} bytes",
                call.query,
                method.name(),
                call.method.name(),
                call.data.len()
            ))
        }
    };
    match (call.command, call.query) {
        (KEYBOARD, SUPPORT) | (DEFAULT, KEYBOARD_TYPE) => reads(Method::Int4),
        (KEYBOARD, READ_TABLE) => reads(Method::Int128),
        (KEYBOARD, WRITE_TABLE) => {
            if call.method != Method::Int0 || call.data.len() != TABLE {
                return Err(format!(
                    "the table goes by {} with {TABLE} bytes, not by {} with {}",
                    Method::Int0.name(),
                    call.method.name(),
                    call.data.len()
                ));
            }
            let Some(read) = read else {
                return Err("a table is written only right after it was read".into());
            };
            if call.data[0] != FOUR_ZONES {
                return Err(format!("byte 0 is {:02X}, not the four zones' {FOUR_ZONES:02X}", call.data[0]));
            }
            let kept = |r: std::ops::Range<usize>| call.data[r.clone()] == read[r];
            if !kept(0..COLOURS.start) || !kept(COLOURS.end..TABLE) {
                return Err("only the colours may differ from the table read".into());
            }
            if since_write.is_some_and(|t| t < EVERY) {
                return Err("less than a second after the last write".into());
            }
            Ok(())
        }
        (command, query) => Err(format!(
            "command {command:#x}, query type {query:#04x}: not one of the keyboard's calls of section 6"
        )),
    }
}

/// What one call of the method gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Answer {
    /// `rwreturncode`: 0 done.
    pub(super) code: u32,
    /// `data`: as many bytes as the method answers with.
    pub(super) data: Vec<u8>,
}

/// The BIOS method: on Windows the WMI call, in tests a stand-in. Reached only
/// through [`Gated`], each call on a thread of its own (so that one that never comes
/// back can be waited for no longer than [`DEADLINE`]).
pub(super) trait Bios: Clone + Send + 'static {
    /// Makes the call `pass` lets out, once.
    fn call(&mut self, pass: Pass) -> Result<Answer, String>;
}

/// Time, for the pace of the writes: the clock on the wall, or a test's.
pub(super) trait Clock: Send {
    fn now(&self) -> Instant;
    fn sleep(&self, time: Duration);
}

/// The clock on the wall.
pub(super) struct Wall;

impl Clock for Wall {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn sleep(&self, time: Duration) {
        std::thread::sleep(time);
    }
}

/// The meanings of the return codes (section 3.2).
fn said(code: u32) -> &'static str {
    match code {
        2 => "wrong signature",
        3 => "command not available",
        4 => "unknown query type",
        5 => "input or output size wrong",
        6 => "input data missing",
        7 => "input data invalid",
        _ => "not explained",
    }
}

/// What every opening of the keyboard in this process shares ([`process`]; tests make
/// their own). The BIOS's part is read and set only in [`Gated::send`] and by its
/// call's thread when the call comes back; the Linux module's files keep their last
/// write here too.
#[derive(Default)]
pub(super) struct Process {
    at: Mutex<At>,
    /// Told when a call came back.
    back: Condvar,
}

#[derive(Default)]
struct At {
    /// A call is out, from right after the gate until it comes back (if it never does,
    /// for good): the next waits for it, at most [`DEADLINE`].
    busy: bool,
    /// The last call at the BIOS was a table read that came back whole: which opening
    /// made it, and what it read.
    read: Option<(u64, Box<[u8; TABLE]>)>,
    /// When the last table write went out, from any opening.
    wrote: Option<Instant>,
    /// Why Candela uses the keyboard no more (a call failed or didn't answer). While it
    /// is set nothing goes out at all; only the user's asking clears it
    /// ([`Process::look_again`]).
    ended: Option<String>,
}

/// The process's.
static PROCESS: LazyLock<Arc<Process>> = LazyLock::new(Arc::default);

/// What the openings in this process share.
pub(super) fn process() -> Arc<Process> {
    Arc::clone(&PROCESS)
}

/// Each opening's own number, for the read mark.
static OPENINGS: AtomicU64 = AtomicU64::new(1);

impl Process {
    fn at(&self) -> MutexGuard<'_, At> {
        self.at.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Why Candela uses the keyboard no more, if it doesn't.
    pub(super) fn ended(&self) -> Option<String> {
        self.at().ended.clone()
    }

    /// Why a look may ask nothing now: the use ended, or a call is still out, which
    /// ends it (no WMI call beside it, and nothing waits behind a call that may never
    /// come back: the user asks again once it did).
    pub(super) fn holds_back(&self) -> Option<String> {
        let mut at = self.at();
        if at.busy {
            at.ended.get_or_insert_with(|| STILL_OUT.to_string());
        }
        at.ended.clone()
    }

    /// Runs `read`, a WMI read beside the BIOS method (the class's definition, before
    /// the first call), as the one call out: not while the use is ended or another is
    /// out, and one that never comes back holds back every call after it, as a stuck
    /// call of the method does.
    pub(super) fn alone<T>(self: &Arc<Self>, read: impl FnOnce() -> T) -> Result<T, String> {
        let out = {
            let mut at = self.at();
            if at.busy {
                at.ended.get_or_insert_with(|| STILL_OUT.to_string());
            }
            if let Some(why) = &at.ended {
                return Err(why.clone());
            }
            at.busy = true;
            at.read = None;
            Out { process: Arc::clone(self), id: 0, read: None }
        };
        let done = read();
        drop(out);
        Ok(done)
    }

    /// Ends the keyboard's use, for `why` (the first reason stays).
    pub(super) fn end(&self, why: &str) {
        self.at().ended.get_or_insert_with(|| why.to_string());
    }

    /// The user asked for the keyboard again: calls may go out again.
    pub(super) fn look_again(&self) {
        self.at().ended = None;
    }

    /// When the last table write went out.
    pub(super) fn wrote(&self) -> Option<Instant> {
        self.at().wrote
    }

    /// A table write goes out at `now` (a zone file of the Linux module).
    pub(super) fn writes(&self, now: Instant) {
        self.at().wrote = Some(now);
    }

    /// The call of opening `id` came back with `read` (a table read that came back
    /// whole), or ended otherwise: the next may go out, and it is the last call at the
    /// BIOS now. Only [`Out`] calls it.
    fn came_back(&self, id: u64, read: Option<Box<[u8; TABLE]>>) {
        let mut at = self.at();
        at.busy = false;
        at.read = read.map(|t| (id, t));
        drop(at);
        self.back.notify_all();
    }
}

/// A call that is out, from right after the gate: when it goes, however the call's
/// thread ends (also by a panic, or when the thread never started), the call counts
/// as back ([`Process::came_back`]). The read mark is set only from `read`, which only
/// an answer that came back fills in; a thread that panicked also ends the use.
struct Out {
    process: Arc<Process>,
    id: u64,
    read: Option<Box<[u8; TABLE]>>,
}

impl Drop for Out {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.read = None;
            self.process.end(ENDED_WITHOUT);
        }
        self.process.came_back(self.id, self.read.take());
    }
}

/// The BIOS behind the gate: every call is built by [`input`], goes through [`gate`]
/// right before it is made, and is made on a thread of its own that is waited for no
/// longer than [`DEADLINE`].
pub(super) struct Gated<B, C> {
    bios: B,
    clock: C,
    process: Arc<Process>,
    /// This opening: another opening's read is no key to this one's write.
    id: u64,
    /// How long one call may take ([`DEADLINE`]; tests wait less).
    deadline: Duration,
}

impl<B: Bios, C: Clock> Gated<B, C> {
    pub(super) fn new(bios: B, clock: C, process: Arc<Process>) -> Self {
        Self { bios, clock, process, id: OPENINGS.fetch_add(1, Ordering::Relaxed), deadline: DEADLINE }
    }

    /// Asks the BIOS: the answer's data, as long as the method's answer. A return code
    /// other than 0 is an error (section 3.2: "not supported here").
    pub(super) fn ask(&mut self, ask: Ask) -> Result<Vec<u8>, String> {
        self.send(input(ask))
    }

    /// Waits until a write may go out: a second after the last one of any opening.
    pub(super) fn wait_to_write(&self) {
        if let Some(at) = self.process.wrote() {
            let now = self.clock.now();
            let next = at + EVERY;
            if now < next {
                self.clock.sleep(next - now);
            }
        }
    }

    /// A call that failed: the keyboard's use ends with it (section 3.2: never again in
    /// a loop), and `why` is the error.
    fn failed(&self, why: String) -> String {
        self.process.end(&why);
        why
    }

    /// The only way to the BIOS: nothing while the keyboard's use is ended, one call at
    /// a time, through the gate, and on a thread of its own. The wait for the call
    /// before has the deadline: if that is still out by then, nothing is sent and the
    /// use ends, as for a call without an answer. A call that goes out has its own
    /// whole deadline, from the moment it is sent.
    fn send(&mut self, call: Call) -> Result<Vec<u8>, String> {
        // Real time: a call that hangs does so on the wall's clock.
        let waited = Instant::now() + self.deadline;
        let mut at = self.process.at();
        loop {
            if let Some(why) = &at.ended {
                return Err(format!("nothing goes out any more: {why}"));
            }
            if !at.busy {
                break;
            }
            let left = waited.saturating_duration_since(Instant::now());
            if left.is_zero() {
                at.ended.get_or_insert_with(|| DIDNT_ANSWER.to_string());
                return Err(format!("{DIDNT_ANSWER}: the call before was still out after {} s", self.deadline.as_secs()));
            }
            at = self.process.back.wait_timeout(at, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        // The last call's read is this opening's key only, and any call takes it away.
        let read = at.read.take().filter(|(id, _)| *id == self.id).map(|(_, table)| table);
        let since = at.wrote.map(|w| self.clock.now().saturating_duration_since(w));
        gate(&call, read.as_deref(), since).map_err(|why| format!("refused before it went out: {why}"))?;
        if call.writes() {
            at.wrote = Some(self.clock.now());
        }
        at.busy = true;
        drop(at);
        let (method, query, reads) = (call.method, call.query, call.reads_table());
        let mut bios = self.bios.clone();
        let out = Out { process: Arc::clone(&self.process), id: self.id, read: None };
        let pass = Pass(call);
        let (tx, rx) = mpsc::channel();
        // (If the thread can't start, `out` goes with it, and the call counts as back.)
        let made = std::thread::Builder::new().name("hp-omen-bios".into()).spawn(move || {
            let mut out = out;
            let answer = bios.call(pass);
            out.read = match &answer {
                Ok(a) if reads && a.code == 0 => a.data.get(..TABLE).and_then(|d| <[u8; TABLE]>::try_from(d).ok()).map(Box::new),
                _ => None,
            };
            drop(out);
            let _ = tx.send(answer);
        });
        if let Err(e) = made {
            return Err(self.failed(format!("the call couldn't start: {e}")));
        }
        let answer = match rx.recv_timeout(self.deadline) {
            Ok(answer) => answer.map_err(|e| self.failed(e))?,
            Err(RecvTimeoutError::Timeout) => {
                // It can't be cancelled: its thread is left alone, and the mark stays
                // until the user asks.
                self.process.end(DIDNT_ANSWER);
                return Err(format!("{DIDNT_ANSWER} within {} s", self.deadline.as_secs()));
            }
            Err(RecvTimeoutError::Disconnected) => return Err(self.failed(ENDED_WITHOUT.into())),
        };
        if answer.code != 0 {
            return Err(self.failed(format!(
                "the BIOS answered {} to query {query:#04x} with return code {} ({})",
                method.name(),
                answer.code,
                said(answer.code)
            )));
        }
        let len = method.answer_len();
        let Some(data) = answer.data.get(..len) else {
            return Err(self.failed(format!("{} answered {} bytes, not {len}", method.name(), answer.data.len())));
        };
        Ok(data.to_vec())
    }
}

/// The gate against the description's forbidden list (section 11), a sweep of other
/// commands and query types, and every way a call could differ from what [`input`]
/// builds: each is refused before the stand-in for the BIOS sees it. And what the
/// openings share: the pace, the read mark, one call at a time, the end of the use.
#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A call as the stand-in for the BIOS saw it: method, command, query, data.
    pub(in crate::hp_omen_laptop) type Seen = (Method, u32, u32, Vec<u8>);

    /// A stand-in for the BIOS: the calls it saw, and what it answers.
    #[derive(Clone, Default)]
    pub(in crate::hp_omen_laptop) struct FakeBios {
        pub(in crate::hp_omen_laptop) seen: Arc<Mutex<Vec<Seen>>>,
        /// What the keyboard holds: its type, its support bits, its table.
        pub(in crate::hp_omen_laptop) state: Arc<Mutex<FakeState>>,
        /// Held by a test: every call waits for it (a BIOS that doesn't answer).
        pub(in crate::hp_omen_laptop) hold: Arc<Mutex<()>>,
        /// How long each next call takes to answer, after `hold` (none: at once).
        pub(in crate::hp_omen_laptop) slow: Arc<Mutex<std::collections::VecDeque<Duration>>>,
    }

    pub(in crate::hp_omen_laptop) struct FakeState {
        pub(in crate::hp_omen_laptop) support: [u8; 4],
        pub(in crate::hp_omen_laptop) kind: [u8; 4],
        pub(in crate::hp_omen_laptop) table: [u8; TABLE],
        /// The return code of the next calls (0: done), and whether the call itself fails.
        pub(in crate::hp_omen_laptop) code: u32,
        pub(in crate::hp_omen_laptop) broken: bool,
        /// Its answers have a byte less than the method's.
        pub(in crate::hp_omen_laptop) short: bool,
        /// The call panics on its thread.
        pub(in crate::hp_omen_laptop) panics: bool,
    }

    /// The table of golden packet 5: byte 0 = 03, the four zones blue, and the
    /// unknown bytes set to values that show if they are moved.
    pub(in crate::hp_omen_laptop) fn golden_table() -> [u8; TABLE] {
        let mut t = [0u8; TABLE];
        for (i, b) in t.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(7) ^ 0x5A;
        }
        t[0] = FOUR_ZONES;
        t[COLOURS].copy_from_slice(&[0x00, 0x00, 0xFF, 0x00, 0x00, 0xFF, 0x00, 0x00, 0xFF, 0x00, 0x00, 0xFF]);
        t
    }

    impl Default for FakeState {
        fn default() -> Self {
            // OM's laptop: support byte 0 = 07, byte 1 = 21 (section 2.2); type 02.
            Self {
                support: [0x07, 0x21, 0, 0],
                kind: [0x02, 0, 0, 0],
                table: golden_table(),
                code: 0,
                broken: false,
                short: false,
                panics: false,
            }
        }
    }

    impl FakeBios {
        pub(in crate::hp_omen_laptop) fn calls(&self) -> Vec<Seen> {
            self.seen.lock().unwrap().clone()
        }

        pub(in crate::hp_omen_laptop) fn clear(&self) {
            self.seen.lock().unwrap().clear();
        }

        pub(in crate::hp_omen_laptop) fn with(&self, f: impl FnOnce(&mut FakeState)) {
            f(&mut self.state.lock().unwrap());
        }

        /// The table writes it saw.
        pub(in crate::hp_omen_laptop) fn writes(&self) -> usize {
            self.calls().iter().filter(|c| c.2 == WRITE_TABLE).count()
        }
    }

    impl Bios for FakeBios {
        fn call(&mut self, pass: Pass) -> Result<Answer, String> {
            drop(self.hold.lock().unwrap_or_else(PoisonError::into_inner));
            let slow = self.slow.lock().unwrap().pop_front();
            if let Some(time) = slow {
                std::thread::sleep(time);
            }
            let call = pass.call();
            self.seen.lock().unwrap().push((call.method(), call.command(), call.query(), call.data().to_vec()));
            if self.state.lock().unwrap().panics {
                panic!("a stand-in for a call that panics");
            }
            let mut s = self.state.lock().unwrap();
            if s.broken {
                return Err("the WMI call failed".into());
            }
            let mut data = vec![0u8; call.method().answer_len()];
            if s.code == 0 {
                match (call.command(), call.query()) {
                    (KEYBOARD, SUPPORT) => data.copy_from_slice(&s.support),
                    (DEFAULT, KEYBOARD_TYPE) => data.copy_from_slice(&s.kind),
                    (KEYBOARD, READ_TABLE) => data.copy_from_slice(&s.table),
                    (KEYBOARD, WRITE_TABLE) => s.table.copy_from_slice(call.data()),
                    _ => {}
                }
            }
            if s.short {
                data.pop();
            }
            Ok(Answer { code: s.code, data })
        }
    }

    /// A clock that moves only when it is slept on, or told to.
    #[derive(Clone)]
    pub(in crate::hp_omen_laptop) struct FakeClock(pub(in crate::hp_omen_laptop) Arc<Mutex<Instant>>);

    impl FakeClock {
        pub(in crate::hp_omen_laptop) fn new() -> Self {
            Self(Arc::new(Mutex::new(Instant::now())))
        }

        pub(in crate::hp_omen_laptop) fn pass(&self, time: Duration) {
            *self.0.lock().unwrap() += time;
        }
    }

    impl Clock for FakeClock {
        fn now(&self) -> Instant {
            *self.0.lock().unwrap()
        }

        fn sleep(&self, time: Duration) {
            self.pass(time);
        }
    }

    impl<B: Bios, C: Clock> Gated<B, C> {
        /// The same opening, whose calls may take `deadline` (each wait for the call
        /// before too).
        pub(in crate::hp_omen_laptop) fn with_deadline(mut self, deadline: Duration) -> Self {
            self.deadline = deadline;
            self
        }
    }

    /// An opening with a process of its own.
    fn gated() -> (Gated<FakeBios, FakeClock>, FakeBios, FakeClock) {
        let (bios, clock) = (FakeBios::default(), FakeClock::new());
        (Gated::new(bios.clone(), clock.clone(), Arc::default()), bios, clock)
    }

    fn call(method: Method, command: u32, query: u32, data: &[u8]) -> Call {
        Call { method, command, query, data: data.to_vec() }
    }

    /// As if opening `g`'s last call had read `table`.
    fn mark_read(g: &Gated<FakeBios, FakeClock>, table: [u8; TABLE]) {
        g.process.at().read = Some((g.id, Box::new(table)));
    }

    const METHODS: [Method; 5] = [Method::Int0, Method::Int4, Method::Int128, Method::Int1024, Method::Int4096];

    /// Golden packet 5 and the reads of section 2.2: the input as the description gives
    /// it, and through the gate.
    #[test]
    fn the_calls_are_the_descriptions() {
        let support = input(Ask::Support);
        assert_eq!((support.method, support.command, support.query), (Method::Int4, 0x20009, 0x01));
        let kind = input(Ask::KeyboardType);
        assert_eq!((kind.method, kind.command, kind.query), (Method::Int4, 0x20008, 0x2B));
        // Golden packet 5: the read by hpqbiosint128, command 131081, type 2, size 0.
        let read = input(Ask::ReadTable);
        assert_eq!((read.method.name(), read.command, read.query, read.data.len()), ("hpqbiosint128", 131081, 2, 0));
        // ...and the write: command 131081, type 3, size 128, by hpqbiosint0.
        let mut table = golden_table();
        table[25..28].copy_from_slice(&[0xFF, 0x00, 0x00]);
        let write = input(Ask::WriteTable(Box::new(table)));
        assert_eq!((write.method.name(), write.command, write.query), ("hpqbiosint0", 131081, 3));
        assert_eq!(write.data, table.to_vec());
        for c in [&support, &kind, &read] {
            assert!(c.data.is_empty());
            assert_eq!(gate(c, None, None), Ok(()));
        }
        assert_eq!(gate(&write, Some(&golden_table()), None), Ok(()));
        assert_eq!(gate(&write, Some(&golden_table()), Some(EVERY)), Ok(()));
        let names: Vec<&str> = METHODS.iter().map(|m| m.name()).collect();
        assert_eq!(names, ["hpqbiosint0", "hpqbiosint4", "hpqbiosint128", "hpqbiosint1024", "hpqbiosint4096"]);
        let lens: Vec<usize> = METHODS.iter().map(|m| m.answer_len()).collect();
        assert_eq!(lens, [0, 4, 128, 1024, 4096]);
    }

    /// Section 11 and a sweep: no other command and no other query type gets past the
    /// gate, by any of the five methods, with or without data, and the stand-in for the
    /// BIOS sees none of them. Each is refused by the gate itself (not by an ended use).
    #[test]
    fn section_11_no_other_command_or_query_type_reaches_the_bios() {
        let allowed = [(KEYBOARD, SUPPORT), (KEYBOARD, READ_TABLE), (KEYBOARD, WRITE_TABLE), (DEFAULT, KEYBOARD_TYPE)];
        let (mut g, bios, _) = gated();
        let mut tried = 0usize;
        let mut try_one = |g: &mut Gated<FakeBios, FakeClock>, command: u32, query: u32| {
            if allowed.contains(&(command, query)) {
                return;
            }
            for method in METHODS {
                for data in [&[][..], &[0u8; 4][..], &[0xE4, 0, 0, 0][..], &golden_table()[..]] {
                    // Also right after a real read of the table: that is no key to anything else.
                    mark_read(g, golden_table());
                    let e = g.send(call(method, command, query, data)).unwrap_err();
                    assert!(e.starts_with("refused before it went out"), "command {command:#x} query {query:#x}: {e}");
                    tried += 1;
                }
            }
        };
        // The forbidden list: the animation table (06 read, 07 write), the light's
        // state (04) and switch (05, Candela writes black instead), every other query
        // type of both commands, and commands 1 and 2.
        for query in [0x04, 0x05, 0x06, 0x07] {
            try_one(&mut g, KEYBOARD, query);
        }
        for query in 0..=0xFFF {
            try_one(&mut g, KEYBOARD, query);
            try_one(&mut g, DEFAULT, query);
        }
        for query in [0x1_0000, 0x2_0008, 0x2_0009, 0x8000_0000, u32::MAX] {
            try_one(&mut g, KEYBOARD, query);
            try_one(&mut g, DEFAULT, query);
        }
        // Other commands, with the query types Candela uses and others.
        let commands = (0..=0x40)
            .chain(0x1_FFF0..=0x2_0020)
            .chain([0x1_0008, 0x1_0009, 0x3_0008, 0x3_0009, 0x2_0108, 0x2_1009, 0x8002_0009, u32::MAX]);
        for command in commands {
            for query in [0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x2B, 0xFF] {
                try_one(&mut g, command, query);
            }
        }
        assert!(tried > 180_000, "{tried}");
        assert!(bios.calls().is_empty(), "the BIOS saw {:?}", bios.calls().first());
        assert_eq!(g.process.ended(), None, "a refusal doesn't end the use: nothing went out");
    }

    /// The four calls themselves, built any other way than [`input`] builds them.
    #[test]
    fn the_four_calls_pass_only_as_input_builds_them() {
        let (mut g, bios, clock) = gated();
        let read = golden_table();
        // The reads: by another method, or with data.
        for (command, query, good) in [(KEYBOARD, SUPPORT, Method::Int4), (DEFAULT, KEYBOARD_TYPE, Method::Int4), (KEYBOARD, READ_TABLE, Method::Int128)] {
            for method in METHODS {
                for data in [&[][..], &[0u8; 4][..], &[0u8; 1][..], &read[..]] {
                    let c = call(method, command, query, data);
                    assert_eq!(gate(&c, None, None).is_ok(), method == good && data.is_empty(), "{query:#x} {}", method.name());
                }
            }
        }
        let mut changed = read;
        changed[COLOURS].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        let write = |data: &[u8], method| call(method, KEYBOARD, WRITE_TABLE, data);
        assert_eq!(gate(&write(&changed, Method::Int0), Some(&read), None), Ok(()));
        // Another method, another length.
        for method in [Method::Int4, Method::Int128, Method::Int1024, Method::Int4096] {
            assert!(gate(&write(&changed, method), Some(&read), None).is_err());
        }
        assert!(gate(&write(&changed[..127], Method::Int0), Some(&read), None).is_err());
        let mut long = changed.to_vec();
        long.push(0);
        assert!(gate(&write(&long, Method::Int0), Some(&read), None).is_err());
        // Not read right before; built from zeros; any byte outside the colours changed.
        assert!(gate(&write(&changed, Method::Int0), None, None).is_err());
        let mut zeros = [0u8; TABLE];
        zeros[0] = FOUR_ZONES;
        zeros[COLOURS].copy_from_slice(&changed[COLOURS]);
        assert!(gate(&write(&zeros, Method::Int0), Some(&read), None).is_err());
        for at in (0..TABLE).filter(|at| !COLOURS.contains(at)) {
            let mut t = changed;
            t[at] ^= 0x01;
            assert!(gate(&write(&t, Method::Int0), Some(&read), None).is_err(), "byte {at}");
        }
        // A table that isn't a four-zone one: byte 0 other than 03, even as read.
        let mut other = read;
        other[0] = 0x02;
        let mut other_changed = other;
        other_changed[25] = 0xFF;
        assert!(gate(&write(&other_changed, Method::Int0), Some(&other), None).is_err());
        // Sooner than a second after the last write.
        assert!(gate(&write(&changed, Method::Int0), Some(&read), Some(EVERY - Duration::from_millis(1))).is_err());
        // Through the gated BIOS: a write without a read, and a write after another call.
        assert!(g.ask(Ask::WriteTable(Box::new(changed))).is_err());
        g.ask(Ask::ReadTable).unwrap();
        g.ask(Ask::Support).unwrap();
        assert!(g.ask(Ask::WriteTable(Box::new(changed))).is_err(), "the read was taken away");
        assert_eq!(bios.calls().len(), 2);
        g.ask(Ask::ReadTable).unwrap();
        g.ask(Ask::WriteTable(Box::new(changed))).unwrap();
        // Twice in a row: the read is used up; and within a second.
        assert!(g.ask(Ask::WriteTable(Box::new(read))).is_err());
        g.ask(Ask::ReadTable).unwrap();
        assert!(g.ask(Ask::WriteTable(Box::new(read))).is_err(), "less than a second");
        clock.pass(EVERY);
        g.ask(Ask::ReadTable).unwrap();
        g.ask(Ask::WriteTable(Box::new(read))).unwrap();
        assert_eq!(bios.writes(), 2);
        assert_eq!(g.process.ended(), None);
    }

    /// A return code other than 0, a short answer or a failed call is an error, and it
    /// ends the keyboard's use for the whole process: nothing more goes out, from any
    /// opening, until the user asks again.
    #[test]
    fn a_failed_call_ends_the_use_until_the_user_asks() {
        let (mut g, bios, _) = gated();
        bios.with(|s| s.code = 3);
        let e = g.ask(Ask::Support).unwrap_err();
        assert!(e.contains("return code 3") && e.contains("command not available"), "{e}");
        assert_eq!(g.process.ended(), Some(e));
        bios.with(|s| s.code = 0);
        let e = g.ask(Ask::ReadTable).unwrap_err();
        assert!(e.starts_with("nothing goes out any more: the BIOS answered"), "{e}");
        let mut other = Gated::new(bios.clone(), FakeClock::new(), Arc::clone(&g.process));
        assert!(other.ask(Ask::ReadTable).is_err(), "another opening neither");
        assert_eq!(bios.calls().len(), 1, "nothing went out after the failed call");
        // Asked again: calls go out; a call that fails ends it again.
        g.process.look_again();
        g.ask(Ask::ReadTable).unwrap();
        bios.with(|s| s.broken = true);
        assert_eq!(g.ask(Ask::ReadTable), Err("the WMI call failed".to_string()));
        assert_eq!(g.process.ended().as_deref(), Some("the WMI call failed"));
        assert!(g.ask(Ask::WriteTable(Box::new(golden_table()))).is_err());
        assert_eq!(bios.writes(), 0);
    }

    /// The pace and the read mark are the process's: a new opening's first write waits
    /// a second after another opening's last, and one opening's read is no key to
    /// another's write, while its own read still is.
    #[test]
    fn the_pace_and_the_read_are_shared_by_every_opening() {
        let (mut first, bios, clock) = gated();
        let mut second = Gated::new(bios.clone(), clock.clone(), Arc::clone(&first.process));
        first.ask(Ask::ReadTable).unwrap();
        first.ask(Ask::WriteTable(Box::new(golden_table()))).unwrap();
        let wrote = clock.now();
        // The second opening reads and writes at once: less than a second after.
        second.ask(Ask::ReadTable).unwrap();
        let e = second.ask(Ask::WriteTable(Box::new(golden_table()))).unwrap_err();
        assert!(e.contains("less than a second"), "{e}");
        // Waited for: a second after the first opening's write.
        clock.pass(Duration::from_millis(400));
        second.wait_to_write();
        assert_eq!(clock.now(), wrote + EVERY);
        // The first opening's read is no key to the second's write...
        first.ask(Ask::ReadTable).unwrap();
        let e = second.ask(Ask::WriteTable(Box::new(golden_table()))).unwrap_err();
        assert!(e.contains("only right after it was read"), "{e}");
        // ...and taken away by the second's call: nor to its own.
        let e = first.ask(Ask::WriteTable(Box::new(golden_table()))).unwrap_err();
        assert!(e.contains("only right after it was read"), "{e}");
        // Its own read is.
        second.ask(Ask::ReadTable).unwrap();
        second.ask(Ask::WriteTable(Box::new(golden_table()))).unwrap();
        assert_eq!(bios.writes(), 2);
    }

    /// The pace: a write waits for its second.
    #[test]
    fn a_write_waits_a_second_after_the_last() {
        let (mut g, _, clock) = gated();
        let start = clock.now();
        g.wait_to_write();
        assert_eq!(clock.now(), start, "no write yet: no wait");
        g.ask(Ask::ReadTable).unwrap();
        g.ask(Ask::WriteTable(Box::new(golden_table()))).unwrap();
        clock.pass(Duration::from_millis(300));
        g.wait_to_write();
        assert_eq!(clock.now(), start + EVERY);
        g.ask(Ask::ReadTable).unwrap();
        g.ask(Ask::WriteTable(Box::new(golden_table()))).unwrap();
    }

    /// A call that doesn't come back counts as failed after the deadline and ends the
    /// use, with its thread left alone; a call that waits for it waits no longer than
    /// the deadline either, and goes out once the hung one came back.
    #[test]
    fn a_call_that_doesnt_answer_is_waited_for_no_longer_than_the_deadline() {
        let (mut g, bios, clock) = gated();
        g.deadline = Duration::from_millis(100);
        let mut other = Gated::new(bios.clone(), clock, Arc::clone(&g.process));
        other.deadline = Duration::from_millis(100);
        let held = bios.hold.lock().unwrap();
        let asked = Instant::now();
        let e = g.ask(Ask::Support).unwrap_err();
        assert!(e.starts_with(DIDNT_ANSWER), "{e}");
        assert!(asked.elapsed() < Duration::from_secs(5));
        assert_eq!(g.process.ended().as_deref(), Some(DIDNT_ANSWER));
        // Ended: nothing goes out, at once.
        let e = other.ask(Ask::Support).unwrap_err();
        assert!(e.starts_with("nothing goes out any more"), "{e}");
        // Asked again while the hung call is still out: the wait ends at the deadline.
        g.process.look_again();
        let e = other.ask(Ask::Support).unwrap_err();
        assert!(e.contains("the call before was still out"), "{e}");
        assert_eq!(g.process.ended().as_deref(), Some(DIDNT_ANSWER));
        // It comes back after all: calls go out again once the user asks.
        drop(held);
        let deadline = Instant::now() + Duration::from_secs(30);
        while g.process.at().busy {
            assert!(Instant::now() < deadline, "the hung call came back");
            std::thread::sleep(Duration::from_millis(1));
        }
        g.process.look_again();
        other.ask(Ask::Support).unwrap();
        assert_eq!(bios.calls().len(), 2, "the hung call and the last");
    }

    /// Waits until a call is out.
    fn until_out(process: &Process) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !process.at().busy {
            assert!(Instant::now() < deadline, "a call went out");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// A call that waited for the one before and then goes out has its own whole
    /// deadline: the call before comes back after 80 % of the wait, and the answer then
    /// takes longer than what was left of the wait, and still counts.
    #[test]
    fn a_call_that_waited_has_its_own_whole_deadline() {
        let (first, bios, clock) = gated();
        let wait = Duration::from_millis(1000);
        let mut first = first.with_deadline(wait);
        let process = Arc::clone(&first.process);
        let mut second = Gated::new(bios.clone(), clock, Arc::clone(&process)).with_deadline(wait);
        // The first answers as soon as it is let go, the second after half the deadline.
        bios.slow.lock().unwrap().extend([Duration::ZERO, wait / 2]);
        let held = bios.hold.lock().unwrap();
        let earlier = std::thread::spawn(move || first.ask(Ask::Support));
        until_out(&process);
        let waiting = std::thread::spawn(move || second.ask(Ask::KeyboardType));
        std::thread::sleep(wait * 8 / 10);
        drop(held);
        assert_eq!(earlier.join().unwrap(), Ok(vec![0x07, 0x21, 0, 0]));
        assert_eq!(waiting.join().unwrap(), Ok(vec![0x02, 0, 0, 0]), "its answer counts");
        assert_eq!(process.ended(), None);
        assert_eq!(bios.calls().len(), 2);
    }

    /// The wait for a call that never comes back ends at the deadline: nothing is sent,
    /// the answer says the call before is still out, and the use ends.
    #[test]
    fn behind_a_call_that_never_comes_back_nothing_is_sent() {
        let (first, bios, clock) = gated();
        let mut first = first.with_deadline(Duration::from_secs(5));
        let process = Arc::clone(&first.process);
        let mut second = Gated::new(bios.clone(), clock, Arc::clone(&process)).with_deadline(Duration::from_millis(100));
        let held = bios.hold.lock().unwrap();
        let earlier = std::thread::spawn(move || first.ask(Ask::Support));
        until_out(&process);
        let e = second.ask(Ask::KeyboardType).unwrap_err();
        assert!(e.contains("the call before was still out"), "{e}");
        assert_eq!(process.ended().as_deref(), Some(DIDNT_ANSWER));
        drop(held);
        earlier.join().unwrap().unwrap();
        assert_eq!(bios.calls().len(), 1, "the BIOS saw no second call");
        assert_eq!(bios.calls()[0].2, SUPPORT);
    }

    /// An answer with fewer bytes than its method's ends the use (section 3.2).
    #[test]
    fn a_short_answer_ends_the_use() {
        let (mut g, bios, _) = gated();
        bios.with(|s| s.short = true);
        let e = g.ask(Ask::Support).unwrap_err();
        assert_eq!(e, "hpqbiosint4 answered 3 bytes, not 4");
        assert_eq!(g.process.ended().as_deref(), Some(e.as_str()));
        assert!(g.ask(Ask::Support).unwrap_err().starts_with("nothing goes out any more"));
        assert_eq!(bios.calls().len(), 1);
    }

    /// A call whose thread panics is out no more, sets no read mark, ends the use, and
    /// is said in its own words, not as a call without an answer.
    #[test]
    fn a_call_whose_thread_panics_ends_the_use_and_is_out_no_more() {
        let (mut g, bios, _) = gated();
        bios.with(|s| s.panics = true);
        let asked = Instant::now();
        let e = g.ask(Ask::ReadTable).unwrap_err();
        assert_eq!(e, ENDED_WITHOUT);
        assert!(asked.elapsed() < Duration::from_secs(5), "not waited for until the deadline");
        assert_eq!(g.process.ended().as_deref(), Some(ENDED_WITHOUT));
        let at = g.process.at();
        assert!(!at.busy, "nothing is out");
        assert!(at.read.is_none(), "no read mark");
        drop(at);
        // The user asks again: the next call goes out at once.
        g.process.look_again();
        bios.with(|s| s.panics = false);
        g.ask(Ask::ReadTable).unwrap();
        assert_eq!(bios.calls().len(), 2);
    }

    /// The class's read beside the method: never while a call is out (that ends the
    /// use, and the read isn't made), and one that never comes back holds back the
    /// calls after it.
    #[test]
    fn the_class_read_is_one_call_out_too() {
        let (g, bios, _) = gated();
        let process = Arc::clone(&g.process);
        let mut g = g.with_deadline(Duration::from_millis(50));
        assert_eq!(process.alone(|| 7), Ok(7));
        assert!(!process.at().busy);
        // A read of the class that is still out: the method's next call waits for it.
        process.at().busy = true;
        let mut read = false;
        assert_eq!(process.alone(|| read = true), Err(STILL_OUT.to_string()));
        assert!(!read, "not made");
        assert_eq!(process.ended().as_deref(), Some(STILL_OUT));
        process.look_again();
        assert!(g.ask(Ask::Support).unwrap_err().contains("the call before was still out"));
        assert!(bios.calls().is_empty());
    }
}

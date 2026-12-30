//! Another program on a QMK keyboard's raw HID interface (usage page FF60, usage 61): the
//! VIA app, the Vial app, Keychron's Launcher. Every open handle gets a copy of every
//! reply, and the Vial app takes the first report it reads as its answer, Candela's too
//! (`docs/protocols/via.md`, section 12). So while another program uses the keyboard,
//! Candela sends it nothing, not even to tidy up.
//!
//! Shared by the drivers that speak on that interface ([`crate::via`],
//! [`crate::keychron_qmk`]) and by their keys ([`crate::via_keymap`]), which go through
//! the same handle ([`Watched`]). Built from the descriptions: via.md, section 14,
//! question 18, and `docs/protocols/via-keymaps.md`, sections 5 and 12 and section 14,
//! question 11.
//!
//! - **Noticing it** ([`Watch`]): every request Candela sends waits for its reply; a
//!   report that answers one (its command, and the byte after it where the firmware keeps
//!   that) is Candela's, and the request is done. One that answers none, with the first
//!   byte of a request (VIA's and Vial's commands, and on Keychron's boards Keychron's
//!   own), is another program's. A request that got no reply in time
//!   may still get it late: it waits until a read finds nothing queued [`LATE`] or more
//!   after it went out, so a reply that sat in the buffer is never another program's for
//!   the time it sat there. A second reply to a question about the lighting or the board
//!   ([`ECHOED`]) counts for nobody while the request is less than [`ECHO`] old: some firmware answers a request twice, and Candela
//!   shut itself out of such a keyboard (0.2.0-beta.4 to beta.6: a Q6 HE 8K's second
//!   answer to `02 03`). Every other report counts. Reports a board
//!   sends by itself (16, `A3`, `A7`, a receiver's `B2` and `BC`, section 5 of
//!   via-keymaps.md) and FF (not handled) never count, and neither does any report whose
//!   first byte is no command of the descriptions' tables ([`COMMANDS`]): logged at debug,
//!   once a minute per first byte.
//! - **Before each write** what is already there is read without waiting, and counted
//!   too; it is kept for the reads after, so a driver that reads its acknowledgements
//!   after several writes still finds them. While nothing is sent, [`Watched::listen`]
//!   reads it the same way.
//! - **The pause**: after another program's report nothing goes out for [`QUIET`], and
//!   each further one starts it again. A write meanwhile is held back
//!   ([`HELD`], [`held`]); the drivers count that as cut short, not as the device's
//!   error. The pause goes on on a handle opened after ([`Pauses`]).
//! - **An opening** ([`Watched::ready`]) sends nothing during a pause; otherwise it drops
//!   what is queued and listens for [`LISTEN`] before Candela's first request. Another
//!   program's report then starts a pause, and the opening is given up ([`OPENS_LATER`]).
//!   The service tries it again 15 s later, after that pause has ended: what keeps such a
//!   try from sending is its listening, [`LISTEN_AGAIN`] on a keyboard whose opening was
//!   given up, so that a program that talks at least that often is heard. When that long a
//!   listening heard nothing, what comes among the answers to the opening's own requests
//!   is the keyboard's, whatever it looks like: nothing it does can keep it out of the list
//!   for good. (Not built: a handle that stays open and listens while it waits.)

use crate::hid_util::HidIo;
use crate::via_keymap::KeyStore;
use candela_core::keymap::{Board, Change, KeepsKeys, Keys, NotWritten, Saved};
use candela_core::{DeviceError, DeviceResult};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// Bytes in every request and reply, without hidapi's report-number byte.
pub(crate) const REPORT_LEN: usize = 32;
/// How long Candela sends nothing after another program's report.
pub(crate) const QUIET: Duration = Duration::from_secs(10);
/// How long a request of Candela's that got no reply in time may still get one, late:
/// longer than any time limit Candela waits for one (100 ms for the lighting, 3 s for a
/// key). Counted up to a read that finds nothing queued ([`Watch::heard_nothing`]).
pub(crate) const LATE: Duration = Duration::from_secs(5);
/// How long after a request of Candela's further reports of its kind (its command, and the
/// byte after it where the firmware keeps that) are taken for more answers to it. Another
/// program that asks the same thing within that second isn't noticed by it, but by the
/// other things it asks: none of them uses one command only.
pub(crate) const ECHO: Duration = Duration::from_secs(1);
/// The commands that holds for: the board's values, the lighting, Keychron's own. Not
/// those of the keys (04 to 06, 0C to 15): while a key is written every report counts.
const ECHOED: &[u8] = &[0x01, 0x02, 0x07, 0x08, 0xA0, 0xA1, 0xA2, 0xA8];
/// How long an opening listens, sending nothing, before Candela's first request.
pub(crate) const LISTEN: Duration = Duration::from_millis(300);
/// How long it listens on a keyboard whose opening was given up for another program
/// ([`Pauses`]): the service's next try comes after the pause has ended, and only this
/// keeps it from talking over a program that talks at least this often.
pub(crate) const LISTEN_AGAIN: Duration = Duration::from_secs(2);
/// How long a given-up opening is remembered after the report that gave it up: a
/// keyboard gone meanwhile keeps no entry for ever.
const GIVEN_UP_FOR: Duration = Duration::from_secs(600);
/// How long a stop waits for the rest of a pause before it puts the lighting back. 3 s, not
/// the 5 s the review asked for: the service waits 5 s for a device to stop
/// (`Timing::stop_wait` in the daemon), and the put-back after the wait must fit in that too.
pub(crate) const STOP_WAIT: Duration = Duration::from_secs(3);
/// Between two looks while a stop waits.
const STEP: Duration = Duration::from_millis(50);
/// At most this many requests wait for their replies, and this many reports are kept
/// that were read ahead.
const KEPT_MAX: usize = 128;
/// How often a report that doesn't count is logged, per first byte.
const LOG_EVERY: Duration = Duration::from_secs(60);
/// The first bytes of a report that may count as another program's: VIA's commands and
/// Vial's, from the descriptions' command tables only. VIA's are 01 to 15 (via.md, section 6
/// and section 11 with its table of reads; via-keymaps.md, section 4.2); 16 isn't one, the
/// VIA app takes it as a report the keyboard sends by itself (via.md, section 11). Vial's is
/// FE (via.md, sections 6 and 11).
const COMMANDS: &[u8] = &[
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F,
    0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0xFE,
];
/// Keychron's own commands, which count on Keychron's and Lemokey's boards: protocol,
/// firmware, features, per-key RGB (the command table of [`crate::keychron_qmk`]; `A0` and
/// `A2` also in via-keymaps.md, section 6). Not `A3` and `A7`, which the board also sends by
/// itself (via-keymaps.md, section 5), nor the Launcher's `A9` to `AC` (via-keymaps.md,
/// section 11): no source says what a magnetic board sends by itself, and the Launcher is
/// noticed by its other requests (via-keymaps.md, section 12).
pub(crate) const KEYCHRONS_OWN: &[u8] = &[0xA0, 0xA1, 0xA2, 0xA8];
/// Byte 0 of a reply when the firmware has no handler for the request.
const UNHANDLED: u8 = 0xFF;
/// Vial's command, and its read, whose reply writes over byte 0 (via.md, section 14,
/// question 11).
const VIAL: u8 = 0xFE;
const VIAL_READ: u8 = 0x00;
/// Commands whose replies every driver here knows by byte 1 too, which the firmware
/// doesn't write: a value number (02), a layer (04, 05, 14, 15), a channel or value number
/// (07, 08, 09), an offset (12), a sub-command (Keychron's A8). The other replies write
/// over byte 1 (01, 0C, 11, A0 to A3), so only byte 0 tells them.
const KEEPS_BYTE_1: &[u8] = &[0x02, 0x04, 0x05, 0x07, 0x08, 0x09, 0x12, 0x14, 0x15, 0xA8];

/// Why a request didn't go out.
pub(crate) const HELD: &str = "another program is using this keyboard, so Candela sends it nothing";
/// The device's state during a pause: what to do, in one sentence; the "?" says more.
pub(crate) const WARNING: &str = "Another program is using this keyboard, so Candela sends it \
    nothing: close that program, and open it again before you save anything in it.";
/// Why the Keybinds page's routes refuse during a pause.
pub(crate) const KEYS_REFUSED: &str = "another program is using this keyboard: close it, then try again";
/// A note after a stop that couldn't put the lighting back.
pub(crate) const LEFT_SHOWING: &str =
    "Still shows Candela's lighting: another program was using the keyboard when Candela stopped.";
/// Why an opening was given up; the keyboard is opened again later.
pub(crate) const OPENS_LATER: &str =
    "another program is using this keyboard, so Candela sends it nothing and opens it again later";

type Report = [u8; REPORT_LEN];

/// What a keyboard shows at an opening next to the record of a put-back owed to it (a stop
/// while another program used it, or a session that ended without one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Its own lighting, the one kept: nothing to write.
    Own,
    /// What Candela left: its own goes back.
    Candelas,
    /// Neither: it was changed since, and is left as it is.
    Changed,
    /// It can't be told (a value that can't be read back, an effect whose number Candela
    /// didn't know yet): it is left as it is, and may still show Candela's lighting.
    Unknown,
}

/// Says in the log what came of a put-back owed at an opening; `who` names the keyboard,
/// and the lighting system where it has several.
pub(crate) fn settled(who: &str, verdict: Verdict) {
    match verdict {
        Verdict::Own => tracing::debug!("{who}: shows its own lighting already; nothing to put back"),
        Verdict::Candelas => tracing::info!("{who}: still showed the lighting Candela left; its own is back"),
        Verdict::Changed => tracing::info!(
            "{who}: its lighting was changed since Candela left it, so Candela leaves it as it is"
        ),
        Verdict::Unknown => tracing::info!(
            "{who}: Candela can't tell whether it still shows the lighting Candela left, so it \
             leaves it as it is; it may still show Candela's lighting"
        ),
    }
}

/// Whether a brightness read back is the one Candela wrote: the board keeps it in steps of
/// its own and reads it back as up to a few less (via.md, section 4.5: on the matrix up to
/// 4 with the Sharkoon boards' ceiling of 110, 1 with 255; it holds for ceilings of about
/// 64 and up, and for RGB-light limits of 80 and up). Not for the backlight, whose few
/// steps read back much lower.
pub(crate) fn about(read: u8, written: u8) -> bool {
    read <= written && written - read <= 4
}

/// The first 8 bytes of a report, as the logs show them.
fn hex8(report: &[u8]) -> String {
    report.iter().take(8).map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

/// Whether `e` says that a request was held back during a pause.
pub(crate) fn held(e: &DeviceError) -> bool {
    matches!(e, DeviceError::Protocol(why) if why == HELD)
}

/// What a request asks, as its replies tell it: its command, and the byte after it where the
/// firmware keeps that ([`KEEPS_BYTE_1`]).
fn kind(report: &Report) -> [u8; 2] {
    [report[0], if KEEPS_BYTE_1.contains(&report[0]) { report[1] } else { 0 }]
}

/// Time as the drivers see it; tests set their own, which waiting moves on.
#[derive(Clone)]
pub(crate) struct Clock(pub Option<Arc<Mutex<Instant>>>);

impl Default for Clock {
    /// The real one. In tests one that stands still until the test moves it or something
    /// waits, so that an opening's listening ([`LISTEN`]) takes no time there.
    fn default() -> Self {
        if cfg!(test) {
            Self(Some(Arc::new(Mutex::new(Instant::now()))))
        } else {
            Self(None)
        }
    }
}

/// When the last pause ends on each keyboard, by the path of its HID interface: a handle
/// opened after another (a Reconnect, a device lost and found) goes on with it. (The
/// service's try after [`OPENS_LATER`] comes after it has ended.) Also the keyboards whose
/// opening was given up for another program, until one went through ([`LISTEN_AGAIN`]).
/// A clone shares them.
#[derive(Clone, Default)]
pub(crate) struct Pauses(Arc<Mutex<Book>>);

#[derive(Default)]
struct Book {
    ends: HashMap<String, Instant>,
    /// The time of the report that gave the last opening up, by path.
    given_up: HashMap<String, Instant>,
}

impl Pauses {
    /// The service's. Drivers built in tests have a `default()` of their own.
    pub(crate) fn service() -> Self {
        static SERVICE: OnceLock<Pauses> = OnceLock::new();
        SERVICE.get_or_init(Self::default).clone()
    }

    fn lock(&self) -> MutexGuard<'_, Book> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether an opening on `path` was given up for another program, and none went through
    /// since ([`GIVEN_UP_FOR`]).
    fn given_up(&self, path: &str, now: Instant) -> bool {
        let mut book = self.lock();
        book.given_up.retain(|_, at| now.saturating_duration_since(*at) < GIVEN_UP_FOR);
        book.given_up.contains_key(path)
    }
}

#[cfg(test)]
impl Pauses {
    /// Marks an opening on `path` as given up `at` ([`Watched::give_up`]).
    pub(crate) fn mark(&self, path: &str, at: Instant) {
        self.lock().given_up.insert(path.to_string(), at);
    }

    /// Whether an opening on `path` is marked as given up.
    pub(crate) fn marked(&self, path: &str) -> bool {
        self.lock().given_up.contains_key(path)
    }
}

impl Clock {
    pub(crate) fn now(&self) -> Instant {
        match &self.0 {
            Some(t) => *t.lock().unwrap_or_else(|e| e.into_inner()),
            None => Instant::now(),
        }
    }

    /// Waits `d`; a test's clock moves on by it instead.
    pub(crate) fn sleep(&self, d: Duration) {
        match &self.0 {
            Some(t) => *t.lock().unwrap_or_else(|e| e.into_inner()) += d,
            None => std::thread::sleep(d),
        }
    }
}

/// Whether another program uses the keyboard (see the module).
pub(crate) struct Watch {
    pub clock: Clock,
    /// Commands whose replies count besides VIA's and Vial's ([`KEYCHRONS_OWN`]).
    also: &'static [u8],
    /// Candela's requests that got no reply yet, with when they went out.
    waiting: VecDeque<(Report, Instant)>,
    /// The kinds of request Candela sent lately, with when each last went out ([`ECHO`]).
    asked: Vec<([u8; 2], Instant)>,
    /// This opening listened [`LISTEN_AGAIN`] and heard nothing: until it is through,
    /// what comes is an answer to its own requests.
    alone: bool,
    /// Until when Candela sends nothing.
    quiet_until: Option<Instant>,
    /// A request was held back since [`Watch::take_held`] was asked.
    held: bool,
    /// Where the end of each pause is kept for the handles opened after, and the path of
    /// this one's interface ([`Watched::at`]).
    pauses: Option<(Pauses, String)>,
    /// When a report that doesn't count was last logged, per first byte.
    logged: Vec<(u8, Instant)>,
    /// What was logged, for the tests.
    #[cfg(test)]
    log: Vec<String>,
}

impl Watch {
    fn new() -> Self {
        Self {
            clock: Clock::default(),
            also: &[],
            waiting: VecDeque::new(),
            asked: Vec::new(),
            alone: false,
            quiet_until: None,
            held: false,
            pauses: None,
            logged: Vec::new(),
            #[cfg(test)]
            log: Vec::new(),
        }
    }

    /// Whether a report with this first byte answers a request: VIA's and Vial's commands
    /// ([`COMMANDS`]), and those of [`Watch::also`].
    fn counts(&self, command: u8) -> bool {
        COMMANDS.contains(&command) || self.also.contains(&command)
    }

    /// A report that doesn't count, at debug: once a minute per first byte.
    fn not_counted(&mut self, report: &Report, now: Instant, why: &str) {
        let first = report[0];
        match self.logged.iter_mut().find(|(b, _)| *b == first) {
            Some((_, at)) if now.saturating_duration_since(*at) < LOG_EVERY => return,
            Some((_, at)) => *at = now,
            None => self.logged.push((first, now)),
        }
        let line = format!(
            "a QMK keyboard sent a report that {why} ({}): not another program's, so Candela goes on",
            hex8(report)
        );
        tracing::debug!("{line}");
        #[cfg(test)]
        self.log.push(line);
    }

    /// Candela sends `request` (without the report number).
    fn sending(&mut self, request: &[u8]) {
        let mut bytes = [0u8; REPORT_LEN];
        let n = request.len().min(REPORT_LEN);
        bytes[..n].copy_from_slice(&request[..n]);
        if self.waiting.len() == KEPT_MAX {
            self.waiting.pop_front();
        }
        let now = self.clock.now();
        self.waiting.push_back((bytes, now));
        if ECHOED.contains(&bytes[0]) {
            let kind = kind(&bytes);
            match self.asked.iter_mut().find(|(k, _)| *k == kind) {
                Some((_, at)) => *at = now,
                None => self.asked.push((kind, now)),
            }
        }
    }

    /// A read found nothing queued, so every report that came before was heard: a request
    /// that went out [`LATE`] or more before gets no reply any more. Its age counts up to
    /// such a read, not by the clock alone: a reply that sat in the buffer for seconds,
    /// read after them, is still the request's.
    pub(crate) fn heard_nothing(&mut self) {
        let now = self.clock.now();
        self.waiting.retain(|(_, at)| now.saturating_duration_since(*at) < LATE);
        self.asked.retain(|(_, at)| now.saturating_duration_since(*at) < ECHO);
    }

    /// The waiting request `report` answers: of those with its first byte, and its second
    /// where the firmware keeps it ([`KEEPS_BYTE_1`]), or for the Vial read its shape, the
    /// one it repeats most of, the oldest of those. Never stricter than the drivers' own
    /// matching, so that a reply they take as theirs never counts.
    fn answered(&self, report: &Report) -> Option<usize> {
        let mut best: Option<(usize, usize)> = None;
        for (i, (request, _)) in self.waiting.iter().enumerate() {
            let same = if request[..2] == [VIAL, VIAL_READ] {
                if report[12] > 1 || report[13..] != request[13..] {
                    continue;
                }
                0
            } else if report[0] == request[0]
                && (!KEEPS_BYTE_1.contains(&report[0]) || report[1] == request[1])
            {
                report.iter().zip(request).take_while(|(a, b)| a == b).count()
            } else {
                continue;
            };
            if best.is_none_or(|(_, most)| same > most) {
                best = Some((i, same));
            }
        }
        best.map(|(i, _)| i)
    }

    /// A report read from the keyboard; `true` when it is another program's, which starts
    /// the pause again.
    pub(crate) fn heard(&mut self, report: &[u8]) -> bool {
        let Ok(report) = Report::try_from(report) else {
            return false;
        };
        let now = self.clock.now();
        if report[0] == UNHANDLED {
            // Not handled: the rest is the request as sent.
            if let Some(i) = self.waiting.iter().position(|(request, _)| request[1..] == report[1..]) {
                self.waiting.remove(i);
            }
            return false;
        }
        if let Some(i) = self.answered(&report) {
            self.waiting.remove(i);
            return false;
        }
        if !self.counts(report[0]) {
            self.not_counted(&report, now, "starts with no command Candela counts");
            return false;
        }
        let kind = kind(&report);
        if self.asked.iter().any(|(k, _)| *k == kind) {
            self.not_counted(&report, now, "answers a request that had its answer");
            return false;
        }
        if self.alone {
            self.not_counted(&report, now, "came only once Candela asked something");
            return false;
        }
        // Once per pause: the reports that keep it going aren't logged. Nor, but at debug,
        // those of a keyboard whose opening was given up: the service says that once.
        if !self.quiet() {
            let line = format!(
                "another program is using a QMK keyboard ({}): Candela sends it nothing until \
                 that stops",
                hex8(&report)
            );
            if self.pauses.as_ref().is_some_and(|(pauses, path)| pauses.given_up(path, now)) {
                tracing::debug!("{line}");
            } else {
                tracing::info!("{line}");
                #[cfg(test)]
                self.log.push(line);
            }
        }
        let until = now + QUIET;
        self.quiet_until = Some(until);
        if let Some((pauses, path)) = &self.pauses {
            let mut book = pauses.lock();
            book.ends.retain(|_, end| *end > now);
            book.ends.insert(path.clone(), until);
        }
        true
    }

    /// Candela sends nothing now.
    pub(crate) fn quiet(&self) -> bool {
        self.quiet_until.is_some_and(|t| self.clock.now() < t)
    }

    /// Whether a request was held back since the last time this was asked.
    pub(crate) fn take_held(&mut self) -> bool {
        std::mem::take(&mut self.held)
    }
}

/// The keyboard's handle as everything Candela sends and reads goes through it, for the
/// lighting and for the keys.
pub(crate) struct Watched<I> {
    pub io: I,
    pub watch: Watch,
    /// Reports read ahead before a write, for the reads after it (already heard).
    ahead: VecDeque<Vec<u8>>,
}

impl<I: HidIo> Watched<I> {
    pub(crate) fn new(io: I) -> Self {
        Self {
            io,
            watch: Watch::new(),
            ahead: VecDeque::new(),
        }
    }

    /// Counts the replies to these commands too ([`KEYCHRONS_OWN`]).
    pub(crate) fn also_counting(mut self, commands: &'static [u8]) -> Self {
        self.watch.also = commands;
        self
    }

    /// Keeps the end of each pause for the handles opened after this one on `path` (the
    /// interface's); a pause that the handle before began goes on here ([`Pauses`]).
    pub(crate) fn at(mut self, path: &str, pauses: Pauses) -> Self {
        let until = pauses.lock().ends.get(path).copied();
        if let Some(until) = until.filter(|t| *t > self.watch.clock.now()) {
            self.watch.quiet_until = Some(until);
        }
        self.watch.pauses = Some((pauses, path.to_string()));
        self
    }

    /// Readies a handle just opened for Candela's first request. During a pause that the
    /// handle before began nothing is read or sent. Otherwise what is queued is dropped,
    /// unheard (at most `max`: after a reconnect they may be late replies to the handle
    /// before), and what comes in the next [`LISTEN`] is heard, as everything after; in
    /// the next [`LISTEN_AGAIN`] where an opening was given up before. How many reports
    /// were dropped; while another program uses the keyboard an error ([`OPENS_LATER`]):
    /// the opening is given up with nothing sent, and tried later.
    pub(crate) fn ready(&mut self, max: usize) -> DeviceResult<usize> {
        if self.quiet() {
            return Err(self.give_up());
        }
        let dropped = self.drain(max);
        let now = self.watch.clock.now();
        let again = self.watch.pauses.as_ref().is_some_and(|(pauses, path)| pauses.given_up(path, now));
        let until = now + if again { LISTEN_AGAIN } else { LISTEN };
        loop {
            self.listen();
            if self.quiet() {
                return Err(self.give_up());
            }
            let now = self.watch.clock.now();
            if now >= until {
                self.watch.alone = again;
                return Ok(dropped);
            }
            self.watch.clock.sleep(STEP.min(until - now));
        }
    }

    /// The opening is given up for another program ([`OPENS_LATER`]): the keyboard's next
    /// openings listen longer, until one goes through ([`Watched::opened`]).
    pub(crate) fn give_up(&mut self) -> DeviceError {
        let now = self.watch.clock.now();
        let last = self.watch.quiet_until.and_then(|until| until.checked_sub(QUIET)).unwrap_or(now);
        if let Some((pauses, path)) = &self.watch.pauses {
            pauses.lock().given_up.insert(path.clone(), last);
        }
        DeviceError::Protocol(OPENS_LATER.into())
    }

    /// The opening went through: the next ones on this keyboard listen as long as a first.
    /// (Not when [`Watched::ready`] has listened: the reads after it can still be cut
    /// into, and the opening given up.)
    pub(crate) fn opened(&mut self) {
        self.watch.alone = false;
        if let Some((pauses, path)) = &self.watch.pauses {
            pauses.lock().given_up.remove(path);
        }
    }

    /// Reads what is already there without waiting, each report heard. Between two
    /// requests nobody waits for those reports any more: they are dropped.
    pub(crate) fn listen(&mut self) {
        self.read_ahead(false);
    }

    /// [`Watched::listen`]; with `keep`, the reports stay for the reads after (before a
    /// write, whose driver may still read the acknowledgements of the writes before it).
    fn read_ahead(&mut self, keep: bool) {
        let mut buf = [0u8; REPORT_LEN];
        for _ in 0..KEPT_MAX {
            match self.io.read_timeout(&mut buf, 0) {
                Ok(n) if n > 0 => {
                    let n = n.min(REPORT_LEN);
                    self.watch.heard(&buf[..n]);
                    if keep {
                        if self.ahead.len() == KEPT_MAX {
                            self.ahead.pop_front();
                        }
                        self.ahead.push_back(buf[..n].to_vec());
                    }
                }
                Ok(_) | Err(DeviceError::Timeout) => {
                    self.watch.heard_nothing();
                    break;
                }
                Err(_) => break,
            }
        }
    }

    /// Reads and drops what is queued before Candela's first request, unheard (at most
    /// `max`). How many there were.
    fn drain(&mut self, max: usize) -> usize {
        self.ahead.clear();
        let mut buf = [0u8; REPORT_LEN];
        let mut dropped = 0;
        while dropped < max && matches!(self.io.read_timeout(&mut buf, 0), Ok(n) if n > 0) {
            dropped += 1;
        }
        dropped
    }

    /// Whether another program uses the keyboard, so that Candela sends nothing now.
    pub(crate) fn quiet(&self) -> bool {
        self.watch.quiet()
    }

    /// Whether a request was held back since the last time this was asked.
    pub(crate) fn take_held(&mut self) -> bool {
        self.watch.take_held()
    }

    /// Waits, sending nothing and listening all the while, until the pause is over, for
    /// at most `most`. Whether it is over.
    pub(crate) fn wait_quiet(&mut self, most: Duration) -> bool {
        let until = self.watch.clock.now() + most;
        loop {
            self.listen();
            if !self.watch.quiet() {
                return true;
            }
            if self.watch.clock.now() >= until {
                return false;
            }
            self.watch.clock.sleep(STEP);
        }
    }
}

impl<I: HidIo> HidIo for Watched<I> {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.read_ahead(true);
        if self.watch.quiet() {
            self.watch.held = true;
            return Err(DeviceError::Protocol(HELD.into()));
        }
        self.watch.sending(data.get(1..).unwrap_or_default());
        self.io.write(data)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        if let Some(r) = self.ahead.pop_front() {
            let n = r.len().min(buf.len());
            buf[..n].copy_from_slice(&r[..n]);
            return Ok(n);
        }
        let n = self.io.read_timeout(buf, timeout_ms).inspect_err(|e| {
            if matches!(e, DeviceError::Timeout) {
                self.watch.heard_nothing();
            }
        })?;
        self.watch.heard(&buf[..n.min(buf.len())]);
        Ok(n)
    }

    // The raw interface has no feature reports: nothing goes out that way.
    fn send_feature_report(&mut self, _data: &[u8]) -> DeviceResult<()> {
        Err(DeviceError::Unsupported("feature reports on the raw HID interface".into()))
    }

    fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
        Err(DeviceError::Unsupported("feature reports on the raw HID interface".into()))
    }
}

/// A keyboard's keys while another program may use it: during a pause nothing is asked
/// of the keyboard, and the Keybinds page says why ([`KeepsKeys::held_off`]).
pub(crate) struct Guarded<'a, I> {
    pub store: &'a mut KeyStore,
    pub link: &'a mut Watched<I>,
}

impl<I: HidIo> KeepsKeys for Guarded<'_, I> {
    fn ids(&self) -> (u16, u16) {
        self.store.ids()
    }

    fn board(&self) -> &Board {
        self.store.board()
    }

    fn held_off(&self) -> Option<String> {
        self.link.quiet().then(|| KEYS_REFUSED.to_string())
    }

    fn read_keys(&mut self) -> DeviceResult<Keys> {
        self.link.listen();
        if self.link.quiet() {
            return Err(DeviceError::Protocol(HELD.into()));
        }
        let keys = self.store.on(&mut *self.link).read_keys();
        // A reply that didn't come because another program began meanwhile.
        match keys {
            Err(DeviceError::Timeout) if self.link.quiet() => Err(DeviceError::Protocol(HELD.into())),
            keys => keys,
        }
    }

    fn write_key(&mut self, change: &Change, saved: &Saved) -> Result<(), NotWritten> {
        self.link.listen();
        if self.link.quiet() {
            return Err(NotWritten::Refused(KEYS_REFUSED.into()));
        }
        self.store.on(&mut *self.link).write_key(change, saved)
    }
}

/// A scripted keyboard for the tests of the drivers on this interface: what a test puts
/// [`Wire::already`] is there before the next request, the only thing a read that doesn't
/// wait finds; the replies the [`crate::hid_util::MockIo`] holds come only to reads that
/// wait.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct Wire {
    pub mock: crate::hid_util::MockIo,
    waiting: Arc<Mutex<VecDeque<Vec<u8>>>>,
    /// Reports that come after so many reads that don't wait found nothing.
    later: Arc<Mutex<VecDeque<Later>>>,
}

/// A report of [`Wire::after`], and how many more reads that find nothing it waits for.
#[cfg(test)]
type Later = (usize, Vec<u8>);

#[cfg(test)]
impl Wire {
    pub(crate) fn over(mock: &crate::hid_util::MockIo) -> Self {
        Self {
            mock: mock.clone(),
            waiting: Arc::default(),
            later: Arc::default(),
        }
    }

    /// A report that is waiting before the next request goes out.
    pub(crate) fn already(&self, report: Vec<u8>) {
        self.waiting.lock().unwrap().push_back(report);
    }

    /// A report that comes just after a read that doesn't wait found nothing: not there
    /// for the drain of an opening, there for its listening.
    pub(crate) fn later(&self, report: Vec<u8>) {
        self.after(1, report);
    }

    /// A report that comes after `reads` reads that don't wait found nothing (each of an
    /// opening's looks while it listens is one): there only for a listening that long.
    pub(crate) fn after(&self, reads: usize, report: Vec<u8>) {
        self.later.lock().unwrap().push_back((reads, report));
    }
}

#[cfg(test)]
impl HidIo for Wire {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.mock.write(data)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        if let Some(r) = self.waiting.lock().unwrap().pop_front() {
            let n = r.len().min(buf.len());
            buf[..n].copy_from_slice(&r[..n]);
            return Ok(n);
        }
        if timeout_ms == 0 {
            let mut later = self.later.lock().unwrap();
            if let Some((reads, _)) = later.front_mut() {
                *reads = reads.saturating_sub(1);
                if *reads == 0
                    && let Some((_, r)) = later.pop_front()
                {
                    self.waiting.lock().unwrap().push_back(r);
                }
            }
            return Err(DeviceError::Timeout);
        }
        self.mock.read_timeout(buf, timeout_ms)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.mock.send_feature_report(data)
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.mock.get_feature_report(buf)
    }
}

/// A clock the test moves, from now on the watch's.
#[cfg(test)]
pub(crate) fn manual(clock: &mut Clock) -> Arc<Mutex<Instant>> {
    let t = Arc::new(Mutex::new(Instant::now()));
    *clock = Clock(Some(Arc::clone(&t)));
    t
}

#[cfg(test)]
pub(crate) fn advance(clock: &Arc<Mutex<Instant>>, by: Duration) {
    *clock.lock().unwrap() += by;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(bytes: &[u8]) -> Vec<u8> {
        let mut r = vec![0u8; REPORT_LEN];
        r[..bytes.len()].copy_from_slice(bytes);
        r
    }

    fn watch() -> (Watch, Arc<Mutex<Instant>>) {
        let mut w = Watch::new();
        let t = manual(&mut w.clock);
        (w, t)
    }

    #[test]
    fn a_reply_is_candelas_a_second_one_nobodys_and_one_a_second_later_another_programs() {
        let (mut w, t) = watch();
        w.sending(&report(&[0x08, 0x03, 0x01]));
        assert!(!w.heard(&report(&[0x08, 0x03, 0x01, 0x80])));
        // The keyboard answers twice, the second time however late it is read.
        advance(&t, Duration::from_secs(4));
        assert!(!w.heard(&report(&[0x08, 0x03, 0x01, 0x80])));
        assert!(!w.quiet());
        assert!(w.log[0].contains("answers a request that had its answer (08 03 01 80 "), "{}", w.log[0]);
        // Everything that was queued is read: the next one answers nobody's question.
        w.heard_nothing();
        assert!(w.heard(&report(&[0x08, 0x03, 0x01, 0x80])));
        assert!(w.quiet());
    }

    /// Seen on a Keychron Q6 HE 8K (reports of 2026-12-27): a second answer to the matrix
    /// question of one row comes when the next row's is asked, is taken for that one's,
    /// and leaves that one's own answer over, `02 03 01 00 00 00 00 00`.
    #[test]
    fn a_keyboard_that_answers_twice_is_not_another_program() {
        let (mut w, _t) = watch();
        w.also = KEYCHRONS_OWN;
        let asks = |row: u8| report(&[0x02, 0x03, row, 0xFF, 0xFF]);
        w.sending(&asks(0));
        assert!(!w.heard(&report(&[0x02, 0x03, 0])));
        w.sending(&asks(1));
        assert!(!w.heard(&report(&[0x02, 0x03, 0])));
        assert!(!w.heard(&report(&[0x02, 0x03, 1])));
        assert!(!w.heard(&report(&[0x02, 0x03, 1])));
        assert!(!w.quiet());
        // What another program asks beside it is heard as ever.
        assert!(w.heard(&report(&[0x02, 0x01, 0x00])));
    }

    #[test]
    fn what_comes_only_when_candela_asks_doesnt_keep_a_keyboard_shut_for_good() {
        let pauses = Pauses::default();
        let path = "/dev/hidraw7";
        let mock = crate::hid_util::MockIo::new();
        // A first opening listens 300 ms: a report among its answers may be a program's.
        let (mut link, _t) = opening(&Wire::over(&mock), path, &pauses, Duration::ZERO);
        link.ready(64).unwrap();
        assert!(link.watch.heard(&report(&[0x04, 0x00, 0x01, 0x02])));
        link.give_up();
        // The next one hears nothing for 2 s, and the same comes once it asks.
        let (mut link, listened) = listens(&mock, path, &pauses, Duration::from_secs(15));
        assert_eq!(listened, LISTEN_AGAIN);
        assert!(!link.watch.heard(&report(&[0x04, 0x00, 0x01, 0x02])));
        assert!(!link.quiet());
        // Once it is open, a program is noticed again.
        link.opened();
        assert!(link.watch.heard(&report(&[0x04, 0x00, 0x01, 0x02])));
    }

    #[test]
    fn a_reply_for_another_channel_or_layer_is_another_programs() {
        let (mut w, _t) = watch();
        w.sending(&report(&[0x08, 0x03, 0x01]));
        assert!(w.heard(&report(&[0x08, 0x02, 0x01, 0x10])));
        // Candela's own reply still comes, and is still its own.
        assert!(!w.heard(&report(&[0x08, 0x03, 0x01, 0xB9])));
        w.sending(&report(&[0x04, 0x02, 0x00, 0x01]));
        assert!(w.heard(&report(&[0x04, 0x00, 0x00, 0x01, 0x00, 0x29])));
        // The version's reply writes over byte 1: byte 0 tells it.
        w.sending(&report(&[0x01]));
        assert!(!w.heard(&report(&[0x01, 0x00, 0x0D])));
        w.sending(&report(&[0x11]));
        assert!(!w.heard(&report(&[0x11, 0x04])));
    }

    #[test]
    fn a_command_candela_sent_and_had_answered_doesnt_hide_another_programs_replies() {
        let (mut w, _t) = watch();
        for i in 0..5u8 {
            w.sending(&report(&[0x07, 0x03, 0x04, i]));
            assert!(!w.heard(&report(&[0x07, 0x03, 0x04, i])));
        }
        // Another program's 07 within the same second.
        assert!(w.heard(&report(&[0x07, 0x02, 0x01, 0x20])));
    }

    #[test]
    fn a_reply_that_came_late_is_candelas_for_a_few_seconds() {
        let (mut w, t) = watch();
        w.sending(&report(&[0x07, 0x03, 0x01, 0x20]));
        // Its caller gave up; the next request went out, and the late reply comes first.
        advance(&t, Duration::from_millis(300));
        w.sending(&report(&[0x07, 0x03, 0x02, 0x01]));
        assert!(!w.heard(&report(&[0x07, 0x03, 0x01, 0x20])));
        assert!(!w.heard(&report(&[0x07, 0x03, 0x02, 0x01])));
        assert!(!w.quiet());
        // One that never got its reply: once a read found nothing queued [`LATE`] after it,
        // a report like it counts. (Changed in the second round of review: before, the
        // clock alone ended its wait, and a reply that sat in the buffer counted.)
        w.sending(&report(&[0x12, 0x00, 0x00, 0x1C]));
        advance(&t, LATE);
        w.heard_nothing();
        assert!(w.heard(&report(&[0x12, 0x00, 0x00, 0x1C, 0x00, 0x29])));
    }

    #[test]
    fn a_reply_that_sat_in_the_buffer_is_candelas_however_long_it_sat() {
        // A Keychron frame whose last echoes came after the 50 ms it waits for them, read
        // only with the next resend 5.5 s later: still Candela's.
        let (mut w, t) = watch();
        w.also = KEYCHRONS_OWN;
        w.sending(&report(&[0xA8, 0x0A, 0x09, 0x09, 0x10]));
        w.sending(&report(&[0x07, 0x03, 0x01, 0xC8]));
        advance(&t, Duration::from_millis(50));
        w.heard_nothing();
        advance(&t, Duration::from_millis(5450));
        assert!(!w.heard(&report(&[0xA8, 0x0A, 0x00])));
        assert!(!w.heard(&report(&[0x07, 0x03, 0x01, 0xC8])));
        assert!(!w.quiet());
        // The same through the handle: the frame's acknowledgements didn't come in time,
        // and are there before the next write.
        let mock = crate::hid_util::MockIo::new();
        let wire = Wire::over(&mock);
        let mut link = Watched::new(wire.clone()).also_counting(KEYCHRONS_OWN);
        let t = manual(&mut link.watch.clock);
        link.write(&[vec![0u8], report(&[0xA8, 0x0A, 0x09, 0x09, 0x10])].concat()).unwrap();
        let mut buf = [0u8; REPORT_LEN];
        assert!(link.read_timeout(&mut buf, 50).is_err());
        advance(&t, Duration::from_millis(5500));
        wire.already(report(&[0xA8, 0x0A, 0x00]));
        link.write(&[vec![0u8], report(&[0xA8, 0x0A, 0x09, 0x09, 0x10])].concat()).unwrap();
        assert!(!link.quiet());
        assert_eq!(mock.writes().len(), 2);
    }

    #[test]
    fn a_pause_goes_on_on_the_next_handle_whose_opening_sends_nothing() {
        let pauses = Pauses::default();
        let path = "/dev/hidraw7";
        let wire = Wire::over(&crate::hid_util::MockIo::new());
        let mut first = Watched::new(wire.clone()).at(path, pauses.clone());
        let _t = manual(&mut first.watch.clock);
        wire.already(report(&[0x04, 0x00, 0x01, 0x02, 0x00, 0x29]));
        first.listen();
        assert!(first.quiet());
        drop(first);
        // Opened again during the pause (a Reconnect, a device lost and found): nothing
        // goes out, nothing is read.
        let mock = crate::hid_util::MockIo::new();
        let mut wire = Wire::over(&mock);
        wire.already(report(&[0x04, 0x00, 0x01, 0x03]));
        let mut again = Watched::new(wire.clone()).at(path, pauses.clone());
        assert!(again.quiet());
        let e = again.ready(64).unwrap_err();
        assert!(e.to_string().contains(OPENS_LATER), "{e}");
        assert!(mock.writes().is_empty());
        let mut buf = [0u8; REPORT_LEN];
        assert_eq!(wire.read_timeout(&mut buf, 0).unwrap(), REPORT_LEN, "still queued");
        assert!(again.write(&[0u8; REPORT_LEN + 1]).is_err());
        // Another keyboard isn't held up.
        let mut other = Watched::new(Wire::default()).at("/dev/hidraw8", pauses.clone());
        assert_eq!(other.ready(64).unwrap(), 0);
        // 10 s after the last report the opening goes on.
        let t = manual(&mut again.watch.clock);
        advance(&t, QUIET);
        assert_eq!(again.ready(64).unwrap(), 0);
        assert!(again.write(&[0u8; REPORT_LEN + 1]).is_ok());
    }

    #[test]
    fn an_opening_listens_first_and_gives_up_on_another_programs_report() {
        // Queued before: dropped unheard (late replies to the handle before, maybe).
        let mock = crate::hid_util::MockIo::new();
        let wire = Wire::over(&mock);
        wire.already(report(&[0x04, 0x00, 0x01, 0x02]));
        let mut link = Watched::new(wire.clone());
        let start = link.watch.clock.now();
        assert_eq!(link.ready(64).unwrap(), 1);
        assert_eq!(link.watch.clock.now() - start, LISTEN);
        assert!(!link.quiet());
        // Another program's report while it listens: the opening is given up, nothing sent.
        let wire = Wire::over(&mock);
        wire.later(report(&[0x04, 0x00, 0x01, 0x02]));
        let mut link = Watched::new(wire.clone());
        let start = link.watch.clock.now();
        assert!(link.ready(64).unwrap_err().to_string().contains(OPENS_LATER));
        assert!(link.watch.clock.now() - start < LISTEN);
        assert!(link.quiet());
        // A report the board sends by itself doesn't.
        let wire = Wire::over(&mock);
        wire.later(report(&[0x16, 0x01]));
        let mut link = Watched::new(wire.clone());
        assert_eq!(link.ready(64).unwrap(), 0);
        assert!(!link.quiet());
        assert!(mock.writes().is_empty());
    }

    /// A handle on `path` whose clock stands `after` past now.
    fn opening(wire: &Wire, path: &str, pauses: &Pauses, after: Duration) -> (Watched<Wire>, Arc<Mutex<Instant>>) {
        let mut link = Watched::new(wire.clone());
        let t = manual(&mut link.watch.clock);
        advance(&t, after);
        (link.at(path, pauses.clone()), t)
    }

    /// Another program's report while an opening listens: given up.
    fn given_up(mock: &crate::hid_util::MockIo, path: &str, pauses: &Pauses, after: Duration) -> Watched<Wire> {
        let wire = Wire::over(mock);
        wire.later(report(&[0x04, 0x00, 0x01, 0x02]));
        let (mut link, _t) = opening(&wire, path, pauses, after);
        assert!(link.ready(64).unwrap_err().to_string().contains(OPENS_LATER));
        link
    }

    /// How long an opening that hears nothing listens.
    fn listens(mock: &crate::hid_util::MockIo, path: &str, pauses: &Pauses, after: Duration) -> (Watched<Wire>, Duration) {
        let (mut link, t) = opening(&Wire::over(mock), path, pauses, after);
        let start = *t.lock().unwrap();
        assert_eq!(link.ready(64).unwrap(), 0);
        let listened = *t.lock().unwrap() - start;
        (link, listened)
    }

    #[test]
    fn a_try_after_an_opening_given_up_listens_2_s_and_hears_a_program_a_first_would_miss() {
        let pauses = Pauses::default();
        let path = "/dev/hidraw7";
        let mock = crate::hid_util::MockIo::new();
        given_up(&mock, path, &pauses, Duration::ZERO);
        // The service's try 15 s later, the pause over: that program's next report comes 1 s
        // into the listening. Heard: given up, nothing sent.
        let wire = Wire::over(&mock);
        wire.after(21, report(&[0x04, 0x00, 0x01, 0x03]));
        let (mut again, t) = opening(&wire, path, &pauses, Duration::from_secs(15));
        assert!(!again.quiet());
        let start = *t.lock().unwrap();
        let e = again.ready(64).unwrap_err();
        assert!(e.to_string().contains(OPENS_LATER), "{e}");
        assert_eq!(*t.lock().unwrap() - start, Duration::from_secs(1));
        assert!(again.quiet());
        assert!(mock.writes().is_empty());
        // A first opening, of another keyboard, listens 300 ms and doesn't hear it.
        let wire = Wire::over(&mock);
        wire.after(21, report(&[0x04, 0x00, 0x01, 0x03]));
        let (mut first, t) = opening(&wire, "/dev/hidraw8", &pauses, Duration::from_secs(15));
        let start = *t.lock().unwrap();
        assert_eq!(first.ready(64).unwrap(), 0);
        assert_eq!(*t.lock().unwrap() - start, LISTEN);
        assert!(!first.quiet());
    }

    #[test]
    fn the_mark_goes_with_an_opening_that_went_through_or_10_minutes_after_it_was_given_up() {
        let pauses = Pauses::default();
        let path = "/dev/hidraw7";
        let mock = crate::hid_util::MockIo::new();
        given_up(&mock, path, &pauses, Duration::ZERO);
        assert!(pauses.marked(path));
        let (mut link, listened) = listens(&mock, path, &pauses, Duration::from_secs(15));
        assert_eq!(listened, LISTEN_AGAIN);
        // Gone through: the next opening listens as a first one does.
        link.opened();
        assert!(!pauses.marked(path));
        assert_eq!(listens(&mock, path, &pauses, Duration::from_secs(30)).1, LISTEN);
        // Never gone through (the keyboard unplugged meanwhile): the mark goes by itself
        // 10 minutes after the report that gave the opening up.
        given_up(&mock, path, &pauses, Duration::from_secs(45));
        let late = Duration::from_secs(45) + GIVEN_UP_FOR;
        assert_eq!(listens(&mock, path, &pauses, late - Duration::from_secs(1)).1, LISTEN_AGAIN);
        assert_eq!(listens(&mock, path, &pauses, late).1, LISTEN);
        assert!(!pauses.marked(path));
        assert!(mock.writes().is_empty());
    }

    #[test]
    fn openings_given_up_in_a_row_log_the_program_once() {
        let pauses = Pauses::default();
        let mock = crate::hid_util::MockIo::new();
        let lines: usize = (0..3u32)
            .map(|i| given_up(&mock, "/dev/hidraw7", &pauses, Duration::from_secs(15) * i).watch.log.len())
            .sum();
        assert_eq!(lines, 1, "the service says it once: not opened, tried again every 15 s");
        // Another keyboard's is logged.
        assert_eq!(given_up(&mock, "/dev/hidraw8", &pauses, Duration::ZERO).watch.log.len(), 1);
    }

    #[test]
    fn reports_a_keyboard_sends_by_itself_never_count() {
        let (mut w, _t) = watch();
        let mut keychron = Watch::new();
        keychron.also = KEYCHRONS_OWN;
        for r in [
            report(&[0xA3, 0x00, 0x01]),
            report(&[0xA7, 0x11]),
            report(&[0xA7, 0x0D, 0x00, 0x04, 0x7F]),
            report(&[0x16, 0x01]),
            report(&[0xB2, 0x01]),
            report(&[0xBC, 0x00]),
            report(&[UNHANDLED, 0x08, 0x03]),
            report(&[0x00]),
            vec![0x04, 0x00],
        ] {
            assert!(!w.heard(&r), "{r:02X?}");
            assert!(!keychron.heard(&r), "{r:02X?}");
        }
        assert!(!w.quiet() && !keychron.quiet());
        // Keychron's own commands count on Keychron's boards only.
        assert!(!w.heard(&report(&[0xA8, 0x0A, 0x00])));
        assert!(keychron.heard(&report(&[0xA8, 0x0A, 0x00])));
    }

    #[test]
    fn a_pause_is_logged_once_with_the_first_8_bytes_of_its_report() {
        // The Launcher's read of the per-key colours, on a Keychron board.
        let (mut w, t) = watch();
        w.also = KEYCHRONS_OWN;
        assert!(w.heard(&report(&[0xA8, 0x09, 0x00, 0x2A, 0xFF, 0xFF, 0x55, 0xFF, 0xFF])));
        assert_eq!(
            w.log,
            ["another program is using a QMK keyboard (A8 09 00 2A FF FF 55 FF): Candela sends it \
              nothing until that stops"]
        );
        // The reports that keep the pause going aren't logged.
        advance(&t, Duration::from_secs(9));
        assert!(w.heard(&report(&[0x04, 0x00, 0x01, 0x02, 0x00, 0x29])));
        assert_eq!(w.log.len(), 1);
        // A new pause is.
        advance(&t, QUIET);
        assert!(!w.quiet());
        assert!(w.heard(&report(&[0x04, 0x00, 0x01, 0x03, 0x00, 0x2A])));
        assert_eq!(w.log.len(), 2);
        assert!(w.log[1].contains("(04 00 01 03 00 2A 00 00)"), "{}", w.log[1]);
    }

    #[test]
    fn a_report_that_starts_with_no_command_never_pauses_and_is_logged_once_a_minute() {
        // On a Keychron board, the way the Keychron driver watches: every first byte that is
        // no command of the descriptions' tables, the board's own reports among them.
        let mut w = Watch::new();
        let t = manual(&mut w.clock);
        w.also = KEYCHRONS_OWN;
        let firsts: Vec<u8> = (0..=0xFFu8)
            .filter(|b| !COMMANDS.contains(b) && !KEYCHRONS_OWN.contains(b) && *b != UNHANDLED)
            .collect();
        assert_eq!(firsts.len(), 256 - 22 - 4 - 1);
        for &first in &firsts {
            assert!(!w.heard(&report(&[first, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08])));
        }
        assert!(!w.quiet());
        // At debug, with its first 8 bytes, once per first byte.
        assert_eq!(w.log.len(), firsts.len());
        assert_eq!(
            w.log[0],
            "a QMK keyboard sent a report that starts with no command Candela counts (00 01 02 03 \
             04 05 06 07): not another program's, so Candela goes on"
        );
        // Again within the minute: not logged.
        advance(&t, Duration::from_secs(59));
        assert!(!w.heard(&report(&[0xA3, 0x00, 0x01])));
        assert_eq!(w.log.len(), firsts.len());
        // A minute after the first time: logged again.
        advance(&t, Duration::from_secs(1));
        assert!(!w.heard(&report(&[0xA3, 0x00, 0x02])));
        assert_eq!(w.log.len(), firsts.len() + 1);
        assert!(!w.quiet());
    }

    #[test]
    fn the_reply_to_the_vial_read_is_known_by_its_shape() {
        let (mut w, _t) = watch();
        w.sending(&report(&[VIAL, VIAL_READ]));
        // Its bytes 0 to 12 are the board's: 01 00 09 ... with the VialRGB flag 01.
        let mut reply = report(&[0x06, 0x00, 0x00, 0x00, 1, 2, 3, 4, 5, 6, 7, 8]);
        reply[12] = 0x01;
        assert!(!w.heard(&reply));
        assert!(!w.quiet());
        assert!(w.heard(&report(&[VIAL, 0x01])));
    }

    #[test]
    fn the_pause_lasts_10_s_from_the_last_report_and_holds_every_write() {
        let mock = crate::hid_util::MockIo::new();
        let wire = Wire::over(&mock);
        let mut link = Watched::new(wire.clone());
        let t = manual(&mut link.watch.clock);
        wire.already(report(&[0x04, 0x00, 0x01, 0x02, 0x00, 0x29]));
        let held_back = link.write(&[0u8; REPORT_LEN + 1]);
        assert!(matches!(&held_back, Err(e) if held(e)), "{held_back:?}");
        assert!(link.take_held() && !link.take_held());
        assert!(mock.writes().is_empty());
        // What was read ahead is still there for the reads after.
        let mut buf = [0u8; REPORT_LEN];
        assert_eq!(link.read_timeout(&mut buf, 0).unwrap(), REPORT_LEN);
        assert_eq!(buf[..2], [0x04u8, 0x00]);
        advance(&t, Duration::from_secs(9));
        wire.already(report(&[0x04, 0x00, 0x01, 0x03, 0x00, 0x2A]));
        assert!(link.write(&[0u8; REPORT_LEN + 1]).is_err());
        advance(&t, Duration::from_secs(9));
        assert!(link.quiet());
        advance(&t, Duration::from_secs(1));
        assert!(!link.quiet());
        assert!(link.write(&[0u8; REPORT_LEN + 1]).is_ok());
        assert_eq!(mock.writes().len(), 1);
    }

    #[test]
    fn waiting_for_the_end_of_a_pause_gives_up_after_its_time() {
        let mock = crate::hid_util::MockIo::new();
        let wire = Wire::over(&mock);
        let mut link = Watched::new(wire.clone());
        let t = manual(&mut link.watch.clock);
        let start = link.watch.clock.now();
        wire.already(report(&[0x02, 0x01]));
        link.listen();
        assert!(link.quiet());
        // 10 s to go: 3 s aren't enough.
        assert!(!link.wait_quiet(STOP_WAIT));
        assert_eq!(link.watch.clock.now() - start, STOP_WAIT);
        // With 2 s to go: enough, and it ends with the pause.
        advance(&t, Duration::from_secs(5));
        assert!(link.wait_quiet(STOP_WAIT));
        assert_eq!(link.watch.clock.now() - start, QUIET);
        assert!(mock.writes().is_empty());
    }
}

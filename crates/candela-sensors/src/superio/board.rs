//! The Super I/O chips of one PC on Windows: both port pairs opened (7.1), each
//! chip checked (section 5), its headers named (section 9), what a crash left
//! handed back (7.6), reading rounds (7.2) with the I/O lock policy, and the
//! header steps of 7.3 to 7.5. The sensor source and the fan devices share one
//! [`Board`].
//!
//! The lock policy (the project lead's decision on open question 2, see the
//! module's header): a vendor id that stops reading on a classic chip from the
//! NCT6791D on sends Candela to the lock register. Set: the first two times in a
//! session it is cleared again; the third time the chip is no longer read ("the
//! board's firmware keeps locking the monitor"). Not set: the round is skipped,
//! and after three such rounds in a row the chip is no longer read (section 5).
//! Clearing it at detection and after a resume doesn't count (open question 26):
//! after a pause in the rounds longer than [`SLEPT`] the count starts again. A chip
//! no longer read is unlocked once more only to hand back the headers Candela set.
//!
//! Fan control per chip found: none on an ITE chip whose register 0x14 fails the
//! polarity test (open question 38, read at every open, so after every resume
//! too), nor on the Gigabyte chips of open question 41; the gate then takes no
//! header write, or only the saved bytes. The crash recovery is [`super::rescue`].
//!
//! On the EC layout only the NCT6687D on the MSI boards of open question 47,
//! whose identity (7.3.3.1) gives one of the two maps, is driven, and the gate
//! knows that map. After an open (so after every resume) a header there is taken
//! over only after a reading round (open question 47 point 8). Once the fan engine
//! didn't answer (a request left set, no phase, no answer to done), nothing more
//! is sent to it but hand-backs this session (open question 49): a re-scan and a
//! reopened board keep that, and a pause in the rounds longer than [`SLEPT`] (a
//! sleep and wake) ends it.

use super::chips::{self, BoardName, Drive, EcMap, Layout};
use super::control::{self, Taken};
use super::detect::{self, Found, Identity, Probe};
use super::gate::Writes;
use super::device::{self, Backend, ChipInfo, Failure, HeaderNow, Snapshot, TakeResult, Watch};
use super::headers::{self, Header};
use super::lpc::{BOARD_KEEPS, DENIED, Engine, HOLD_WAIT, Lpc, LpcError};
use super::read::{self, Presence, Round};
use super::records::{Record, RecordFile, Saved};
use super::rescue::{self, Recovered};
use super::{Clock, regs};
use candela_core::DeviceError;
use candela_smbus::pawnio::PawnIoExec;
use candela_smbus::sysmutex::SystemMutex;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// What the board offers: LpcIO module instances, the ISA mutex, its name, time.
pub(crate) trait Platform: Send {
    fn module(&mut self) -> Result<Box<dyn PawnIoExec>, String>;
    fn mutex(&mut self) -> Result<Box<dyn SystemMutex>, String>;
    fn board(&mut self) -> BoardName;
    fn clock(&self) -> Arc<dyn Clock>;
}

/// What lasts for the service's whole run ("one session").
#[derive(Default)]
pub(crate) struct Session {
    /// How often the lock came back, per port pair and chip id.
    relocks: HashMap<(u8, u16), u8>,
    /// Chips no longer read, and why.
    stopped: HashMap<(u8, u16), String>,
    /// EC layout: fan engines that stopped answering (open question 49), kept
    /// across a re-scan and a reopened board until a sleep and wake.
    silent: HashMap<(u8, u16), Silent>,
}

/// A fan engine that stopped answering: why, when a round last looked at it, and
/// what the user was told about the headers Candela had then.
struct Silent {
    note: String,
    seen: Instant,
    attention: Option<String>,
}

impl Session {
    /// The engine note of chip `key` at `now`. A pause in the rounds longer than
    /// [`SLEPT`] (a sleep and wake: the firmware starts its engine again) forgets
    /// it; otherwise it is kept and the chip counts as seen now.
    fn silent_note(&mut self, key: (u8, u16), now: Instant) -> Option<String> {
        let s = self.silent.get_mut(&key)?;
        if now.duration_since(s.seen) > SLEPT {
            self.silent.remove(&key);
            return None;
        }
        s.seen = now;
        Some(s.note.clone())
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A round newer than this is used again rather than read anew (7.2's "once a
/// second at most", with room for timing jitter: open question 36).
pub(crate) const ROUND_AGE: Duration = Duration::from_millis(900);

/// A round older than this isn't shown as the present any more.
pub(crate) const STALE: Duration = Duration::from_secs(3);

/// Rounds further apart than this: the PC slept, or the rounds were paused.
pub(crate) const SLEPT: Duration = Duration::from_secs(10);

/// How long a port pair whose mutex was busy at the open is left before it is
/// looked at again.
const RETRY_BUSY: Duration = Duration::from_secs(30);

/// One chip found and checked.
pub(crate) struct ChipState {
    pub found: Found,
    pub identity: Identity,
    pub presence: Presence,
    /// Every output the board wires, with its name (section 9).
    pub headers: Vec<Header>,
    /// Outputs of `presence.maybe` that showed a speed or a duty change (10.2).
    shown: Vec<u8>,
    first_now: HashMap<u8, u8>,
    pub last: Option<(Instant, Round)>,
    /// Rounds read so far.
    pub seq: u64,
    wrong: u8,
    /// When a round was last due.
    tried: Option<Instant>,
    /// After a sleep: no rounds until then.
    rest_until: Option<Instant>,
    pub notes: Vec<String>,
    pub stopped: Option<String>,
    /// Why this chip's headers aren't driven though its kind is (open questions
    /// 38, 41 and 47), and what its gate takes.
    pub no_control: Option<String>,
    pub writes: Writes,
    /// EC layout: the map the identity gave, when Candela drives the board.
    pub ec_map: Option<EcMap>,
    /// EC layout: the fan engine stopped answering this session (open question
    /// 49): why. Only hand-backs are sent then.
    pub engine_note: Option<String>,
}

impl ChipState {
    fn new(found: Found, identity: Identity, presence: Presence, headers: Vec<Header>) -> Self {
        let notes = presence
            .refused
            .iter()
            .map(|&n| format!("Header {n}: not controlled: {}", control::not_following(n)))
            .collect();
        Self {
            found,
            identity,
            presence,
            headers,
            shown: Vec::new(),
            first_now: HashMap::new(),
            last: None,
            seq: 0,
            wrong: 0,
            tried: None,
            rest_until: None,
            notes,
            stopped: None,
            no_control: None,
            writes: Writes::All,
            ec_map: None,
            engine_note: None,
        }
    }

    /// The headers Candela may drive: the [`ChipState::visible`] ones but those
    /// whose bit of 0x13 reads clear on a chip Candela leaves 0x13 alone on.
    pub(crate) fn driven(&self) -> Vec<Header> {
        self.visible()
            .into_iter()
            .filter(|h| !self.presence.refused.contains(&h.n))
            .collect()
    }

    pub(crate) fn key(&self) -> (u8, u16) {
        (self.found.slot, self.found.id)
    }

    /// The headers shown as channels: all but the outputs of 10.2's guess that
    /// never showed a speed or a duty change (nothing else shows them: open
    /// question 35).
    pub(crate) fn visible(&self) -> Vec<Header> {
        self.headers
            .iter()
            .filter(|h| !self.presence.maybe.contains(&h.n) || self.shown.contains(&h.n))
            .cloned()
            .collect()
    }

    /// What 10.1 shows about the chip.
    pub(crate) fn details(&self) -> Vec<String> {
        let f = &self.found;
        let mut out = vec![format!(
            "{} {} (id 0x{:04X}{}) at 0x{:02X}, hardware monitor at 0x{:04X}, through PawnIO's LpcIO module",
            f.chip.maker,
            f.chip.name,
            f.id,
            f.version
                .map(|v| format!(", version {v}"))
                .unwrap_or_default(),
            f.port(),
            f.base
        )];
        if let (Some(c), Some((v1, v2)), Some((y, m, d))) = (
            self.identity.customer,
            self.identity.firmware,
            self.identity.built,
        ) {
            out.push(format!(
                "Firmware {v1}.{v2}, built 20{y:02}-{m:02}-{d:02}, customer id 0x{c:04X}"
            ));
        }
        if f.unlocked_monitor {
            out.push("The board's firmware had locked the hardware monitor (register 0x28 bit 4); Candela unlocked it".into());
        }
        if let Some((_, r)) = &self.last {
            if let Some(live) = r.battery_live {
                out.push(format!(
                    "Battery reading {}",
                    if live {
                        "live"
                    } else {
                        "off (monitoring of the battery is off)"
                    }
                ));
            }
            if let Some(dc) = r.header1_dc {
                out.push(format!(
                    "Header 1 output: {}",
                    if dc { "DC" } else { "PWM" }
                ));
            }
        }
        if headers_6_7_unproven(f.chip.name)
            && self.headers.iter().any(|h| h.n == 6 || h.n == 7)
        {
            out.push(HEADERS_6_7.into());
        }
        if self.ec_map.is_some() {
            out.push(EC_EXPERIMENTAL.into());
            if let Some((_, r)) = &self.last
                && r.ec_status.is_some_and(|v| v & regs::ec::REJECTED != 0)
            {
                out.push(EC_REJECTED.into());
            }
        }
        if let Some(why) = &self.engine_note {
            out.push(why.clone());
        }
        out.extend(self.notes.iter().cloned());
        if let Some(why) = &self.stopped {
            // A refused port says what it means by itself.
            out.push(if why.starts_with(DENIED) { why.clone() } else { format!("No longer read: {why}") });
        }
        out
    }
}

/// Open question 55: the line behind the board's "?" on the EC boards Candela
/// drives.
pub(crate) const EC_EXPERIMENTAL: &str = "Fan control on this board is experimental. MSI Center's fan control and other fan programs must not run at the same time.";

/// The fan engine's status shows its last configuration rejected (4.2).
const EC_REJECTED: &str = "The board's fan engine rejected the last change (register 0xCF8 bit 4): its fans may run at a fixed speed until a change is accepted.";

/// Headers 6 and 7: where these chips show the duty the header runs at, the
/// sources disagree (4.1.3, open questions 19 and 43).
const HEADERS_6_7: &str = "Headers 6 and 7: the sources disagree where this chip shows the speed they run at, so Candela's check that they took a speed proves nothing yet";

fn headers_6_7_unproven(chip: &str) -> bool {
    matches!(
        chip,
        "NCT6791D"
            | "NCT6792D"
            | "NCT6792D-A"
            | "NCT6793D"
            | "NCT6795D"
            | "NCT6796D"
            | "NCT6701D"
            | "NCT6796D-R"
    )
}

/// Why a chip whose kind Candela drives gets no fan control here, and what its
/// gate takes then: the polarity test (open question 38), the Gigabyte chips
/// of open question 41, and an EC-layout board whose identity gives no map
/// (open question 47).
fn refusal(
    found: &Found,
    identity: &Identity,
    polarity: Option<(bool, u8)>,
    board: &BoardName,
) -> Option<(Writes, String)> {
    if found.chip.drive == Drive::Ec
        && let Err(why) = chips::ec_map(&found.chip, found.id, identity.customer, board)
    {
        return Some((Writes::None, why));
    }
    if let Some((false, v)) = polarity {
        return Some((
            Writes::None,
            format!(
                "no fan control: its outputs are set up active low (register 0x14 reads 0x{v:02X}), so every speed would be inverted; readings only"
            ),
        ));
    }
    if chips::gigabyte_unconfirmed(&found.chip, found.version, board) {
        return Some((
            Writes::RestoreOnly,
            "no fan control: taking over its headers isn't confirmed on Gigabyte boards; readings only"
                .into(),
        ));
    }
    None
}

/// The chips of this PC.
pub(crate) struct Board {
    clock: Arc<dyn Clock>,
    pub board: BoardName,
    lpc: Vec<Lpc>,
    pub chips: Vec<ChipState>,
    /// What detection found but doesn't read, and why.
    pub notes: Vec<String>,
    /// When the mutex was busy at the last look, so a port pair wasn't looked at.
    busy: Option<Instant>,
    records: Option<RecordFile>,
    /// The records of the headers taken over this session, also kept here: a
    /// hand-back doesn't depend on the file being readable at that moment. By chip
    /// id, base and header.
    kept: HashMap<(u16, u16, u8), Record>,
    session: Arc<Mutex<Session>>,
    /// What the last crash recovery (7.6) did.
    pub recovered: Vec<String>,
    /// Of those, what the user must see (only a restart helps).
    pub attention: Vec<String>,
}

impl Board {
    /// 7.1: loads the module twice, opens both port pairs, checks the chips and
    /// hands back what a crash left (7.6).
    pub(crate) fn open(
        mut platform: Box<dyn Platform>,
        records: Option<RecordFile>,
        session: Arc<Mutex<Session>>,
    ) -> Result<Self, String> {
        let clock = platform.clock();
        let board = platform.board();
        let mut lpc = Vec::new();
        for slot in 0..2u8 {
            lpc.push(Lpc::new(platform.module()?, platform.mutex()?, slot));
        }
        let mut b = Self {
            clock,
            board,
            lpc,
            chips: Vec::new(),
            notes: Vec::new(),
            busy: None,
            records,
            kept: HashMap::new(),
            session,
            recovered: Vec::new(),
            attention: Vec::new(),
        };
        b.detect(None);
        b.recover(None);
        Ok(b)
    }

    pub(crate) fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.clock)
    }

    /// 7.7 step 2: 7.1 again after a resume (the base or the lock may have
    /// changed), and 7.6 for what is on disk.
    pub(crate) fn reopen(&mut self) {
        self.detect(None);
        self.recover(None);
    }

    /// [`Board::reopen`] for one chip's device (by its key): 7.1 only at its port
    /// pair and 7.6 only for its records, so the headers the other chip's device
    /// drives stay its own.
    pub(crate) fn reopen_chip(&mut self, key: (u8, u16)) {
        self.detect(Some(key.0));
        self.recover(Some(key));
    }

    /// Looks for the chips again when the mutex was busy at the last look and
    /// `after` has passed. Not while Candela has a header: that look would hand it
    /// back (7.6).
    fn retry_busy(&mut self, after: Duration) {
        let due = self
            .busy
            .is_some_and(|at| self.clock.now().duration_since(at) >= after);
        if due && !self.lpc.iter().any(|l| l.gate.any_armed()) {
            self.reopen();
        }
    }

    /// Before the sensor source's rounds: [`Board::retry_busy`], every 30 s.
    pub(crate) fn look_again(&mut self) {
        self.retry_busy(RETRY_BUSY);
    }

    /// At the open: a few seconds' patience with a busy mutex.
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub(crate) fn wait_for_busy(&mut self) {
        for _ in 0..3 {
            if self.busy.is_none() {
                return;
            }
            self.clock.sleep(Duration::from_secs(1));
            self.retry_busy(Duration::ZERO);
        }
    }

    /// 7.1 for both port pairs, or only for `only`: the other's chip is kept as it
    /// is, its gate and the headers armed in it included.
    fn detect(&mut self, only: Option<u8>) {
        let clock = Arc::clone(&self.clock);
        let board = self.board.clone();
        let (kept, mut chips): (Vec<ChipState>, Vec<ChipState>) = std::mem::take(&mut self.chips)
            .into_iter()
            .partition(|c| only.is_some_and(|s| s != c.found.slot));
        chips.clear();
        let mut notes = Vec::new();
        let mut first_base = kept.iter().find(|c| c.found.slot == 0).map(|c| c.found.base);
        let mut busy = false;
        for slot in 0..2u8 {
            let port = if slot == 0 { 0x2E } else { 0x4E };
            if only.is_some_and(|s| s != slot) {
                let text = format!("0x{port:02X}");
                notes.extend(self.notes.iter().filter(|n| n.contains(&text)).cloned());
                continue;
            }
            // A chip this session stopped reading isn't unlocked again either.
            let stopped_here = lock(&self.session)
                .stopped
                .iter()
                .find(|((s, _), _)| *s == slot)
                .map(|(_, why)| why.clone());
            let lpc = &mut self.lpc[usize::from(slot)];
            lpc.gate.allow_lock_clearing(stopped_here.is_none());
            let may_clear = stopped_here.is_none();
            let probe = lpc.hold(&*clock, HOLD_WAIT, |io| {
                detect::open_slot(io, slot, &board, may_clear)
            });
            let found = match probe {
                Ok(Probe::Chip(f)) => *f,
                Ok(Probe::Nothing) => continue,
                Ok(Probe::Bridge) => {
                    notes.push(format!(
                        "0x{port:02X}: the IT8883 bridge answered, so the second ITE chip can't be reached until the next boot (Candela doesn't write the bridge)"
                    ));
                    continue;
                }
                Ok(Probe::Unusable { name, why }) => {
                    match stopped_here {
                        Some(stopped) => notes.push(format!(
                            "{name} at 0x{port:02X}: not read again this session: {stopped}"
                        )),
                        None => notes.push(format!("{name} at 0x{port:02X}: {why}")),
                    }
                    continue;
                }
                Err(e @ LpcError::Denied(_)) => {
                    let taken = !self.kept.is_empty();
                    notes.push(if taken { format!("{e}.") } else { format!("{e}. {BOARD_KEEPS}") });
                    continue;
                }
                Err(e) => {
                    busy |= matches!(e, LpcError::Busy);
                    notes.push(format!("0x{port:02X}: {e}"));
                    continue;
                }
            };
            if slot == 1 && first_base == Some(found.base) {
                notes.push(format!(
                    "0x4E answers with the chip at 0x2E (base 0x{:04X}): it is read once",
                    found.base
                ));
                continue;
            }
            if slot == 0 {
                first_base = Some(found.base);
            }
            if let Some(why) = lock(&self.session).stopped.get(&(slot, found.id)) {
                notes.push(format!(
                    "{} at 0x{port:02X}: not read again this session: {why}",
                    found.chip.name
                ));
                continue;
            }
            let checked = lpc.hold(&*clock, HOLD_WAIT, |io| {
                match detect::check_identity(io, &found)? {
                    Ok(identity) => {
                        let presence = read::presence(io, &found, &board)?;
                        // Open question 38: on every ITE chip, at every open.
                        let polarity = match (found.chip.layout, found.chip.ite) {
                            (Layout::Ite, Some(p)) => Some(regs::ite_polarity(io, found.base, &p)?),
                            _ => None,
                        };
                        Ok(Ok((identity, presence, polarity)))
                    }
                    Err(why) => Ok(Err(why)),
                }
            });
            match checked {
                Ok(Ok((identity, mut presence, polarity))) => {
                    let second = found.chip.ite.is_some_and(|p| p.second);
                    // Open question 47: the map, when the identity gives one; its
                    // channels' commands are read each round.
                    let ec_map = (found.chip.drive == Drive::Ec)
                        .then(|| chips::ec_map(&found.chip, found.id, identity.customer, &board).ok())
                        .flatten();
                    if let Some(map) = ec_map {
                        presence.commands = presence
                            .outputs
                            .iter()
                            .copied()
                            .filter(|&n| map.drives(n - 1))
                            .collect();
                    }
                    let headers = presence
                        .outputs
                        .iter()
                        .filter_map(|&n| headers::header(found.chip.name, second, &board, n))
                        .collect();
                    tracing::info!(
                        "motherboard: {} {} at 0x{port:02X}, hardware monitor at 0x{:04X}",
                        found.chip.maker,
                        found.chip.name,
                        found.base
                    );
                    let refused = refusal(&found, &identity, polarity, &board);
                    let mut state = ChipState::new(found, identity, presence, headers);
                    if let Some((writes, why)) = refused {
                        tracing::warn!("motherboard: {}: {why}", state.found.chip.name);
                        lpc.gate.set_writes(writes);
                        state.writes = writes;
                        state.no_control = Some(why);
                    }
                    lpc.gate.set_ec_map(ec_map);
                    state.ec_map = ec_map;
                    state.engine_note = lock(&self.session).silent_note(state.key(), clock.now());
                    chips.push(state);
                }
                Ok(Err(why)) => notes.push(format!("{} at 0x{port:02X}: {why}", found.chip.name)),
                Err(e @ LpcError::Denied(_)) => {
                    let taken = self.kept.keys().any(|(id, base, _)| *id == found.id && *base == found.base);
                    notes.push(if taken { format!("{e}.") } else { format!("{e}. {BOARD_KEEPS}") });
                }
                Err(e) => {
                    busy |= matches!(e, LpcError::Busy);
                    notes.push(format!("{} at 0x{port:02X}: {e}", found.chip.name));
                }
            }
        }
        self.busy = busy.then(|| self.clock.now());
        for n in &notes {
            tracing::info!("motherboard: {n}");
        }
        chips.extend(kept);
        chips.sort_by_key(|c| c.found.slot);
        self.chips = chips;
        self.notes = notes;
    }

    /// The chip with this key (port pair and id).
    pub(crate) fn find(&self, key: (u8, u16)) -> Option<usize> {
        self.chips.iter().position(|c| c.key() == key)
    }

    /// 7.6 through [`rescue`]: each record (of chip `only`, with its port pair and
    /// id, when given), in one hold of its own (open question 45). Records of chips
    /// not found here stay. Afterwards every gate takes again what its chip's
    /// detection decided.
    fn recover(&mut self, only: Option<(u8, u16)>) {
        if only.is_none() {
            self.recovered.clear();
            self.attention.clear();
        }
        // A silent fan engine's headers stay where they are until a sleep and wake.
        let session = lock(&self.session);
        for chip in self.chips.iter().filter(|c| c.engine_note.is_some()) {
            if let Some(text) = session.silent.get(&chip.key()).and_then(|s| s.attention.clone())
                && !self.attention.contains(&text)
            {
                self.attention.push(text);
            }
        }
        drop(session);
        let Some(file) = self.records.clone() else {
            return;
        };
        let clock = Arc::clone(&self.clock);
        // A record of an older version names no port pair: its recovery would look at
        // both, so it waits for an open of the whole board.
        let which = |r: &Record| only.is_none_or(|(slot, id)| r.id == id && r.slot == Some(slot));
        let done = rescue::recover_some(&mut self.lpc, &*clock, &self.board, &file, &which);
        for chip in &self.chips {
            let gate = &mut self.lpc[usize::from(chip.found.slot)].gate;
            gate.set_writes(chip.writes);
            gate.set_ec_map(chip.ec_map);
        }
        for Recovered { text, restart } in done {
            if restart {
                self.attention.push(text.clone());
            }
            self.recovered.push(text);
        }
    }

    /// One hand-back (7.5) in one hold. `Ok` when every write read back; the
    /// header is then disarmed.
    fn hand_back_step(&mut self, ci: usize, header: u8, saved: Saved) -> Result<(), LpcError> {
        let found = self.chips[ci].found.clone();
        let ec = found.chip.layout == Layout::Ec;
        let clock = Arc::clone(&self.clock);
        let r = self.lpc[usize::from(found.slot)].hold(&*clock, HOLD_WAIT, |io| {
            match found.chip.ite {
                _ if ec => control::ec_hand_back(io, found.base, header - 1, saved)?,
                Some(parts) => control::ite_hand_back(io, found.base, &parts, header, saved)?,
                None => control::nuvoton_hand_back(io, found.base, header, saved)?,
            }
            io.gate.disarm(header);
            Ok(())
        });
        self.engine_failed(ci, &r);
        r
    }

    /// 7.5's failure path: manual 255, if it can be written.
    pub(crate) fn full_speed(&mut self, ci: usize, header: u8) -> Result<(), String> {
        let found = self.chips[ci].found.clone();
        let ec = found.chip.layout == Layout::Ec;
        if ec && let Some(why) = &self.chips[ci].engine_note {
            // 7.3.3.1: manual 255 is a transaction too, only while the firmware
            // still answers them.
            return Err(why.clone());
        }
        let clock = Arc::clone(&self.clock);
        let r = self.lpc[usize::from(found.slot)].hold(&*clock, HOLD_WAIT, |io| {
            match found.chip.ite {
                _ if ec => control::ec_full(io, found.base, header - 1),
                Some(parts) => control::ite_full(io, found.base, &parts, header),
                None => control::nuvoton_full(io, found.base, header),
            }
        });
        self.engine_failed(ci, &r);
        r.map_err(|e| e.to_string())
    }

    /// Open question 49: a fan engine that didn't answer gets nothing more but
    /// hand-backs this session.
    fn engine_failed<T>(&mut self, ci: usize, r: &Result<T, LpcError>) {
        if let Err(e @ LpcError::Engine { what, .. }) = r
            && what.silent()
            && self.chips[ci].engine_note.is_none()
        {
            let note = format!("{e}. {ENGINE_SILENT}");
            tracing::warn!("motherboard: {}: {note}", self.chips[ci].found.chip.name);
            // The headers Candela has stay where they are: the user is told once.
            let chip = &self.chips[ci];
            let gate = &self.lpc[usize::from(chip.found.slot)].gate;
            let held: Vec<&str> = chip
                .headers
                .iter()
                .filter(|h| gate.armed(h.n).is_some())
                .map(|h| h.name.as_str())
                .collect();
            let attention = (!held.is_empty()).then(|| engine_attention(&held));
            if let Some(text) = &attention {
                tracing::warn!("motherboard fans: {text}");
                self.attention.push(text.clone());
            }
            let seen = self.clock.now();
            lock(&self.session).silent.insert(
                self.chips[ci].key(),
                Silent {
                    note: note.clone(),
                    seen,
                    attention,
                },
            );
            self.chips[ci].engine_note = Some(note);
        }
    }

    /// 7.2: reads chip `ci` unless its last round is younger than `max_age`. A
    /// round that can't be had (mutex busy, an echo wrong) is skipped.
    pub(crate) fn refresh(&mut self, ci: usize, max_age: Duration) {
        let now = self.clock.now();
        if self.chips[ci].engine_note.is_some() {
            let mut session = lock(&self.session);
            let key = self.chips[ci].key();
            let told = session.silent.get(&key).and_then(|s| s.attention.clone());
            let note = session.silent_note(key, now);
            drop(session);
            if note.is_none()
                && let Some(text) = told
            {
                self.attention.retain(|t| *t != text);
            }
            self.chips[ci].engine_note = note;
        }
        let chip = &mut self.chips[ci];
        let slept = chip
            .tried
            .replace(now)
            .is_some_and(|t| now.duration_since(t) > SLEPT);
        match chip.rest_until {
            Some(until) if now < until => return,
            Some(_) => chip.rest_until = None,
            // The chip may have lost its state and be locked again: the device opens
            // it afresh first (7.7), and unlocking it now doesn't count.
            None if slept => {
                lock(&self.session).relocks.remove(&chip.key());
                chip.rest_until = Some(now + device::RESUME_WAIT);
                return;
            }
            None => {}
        }
        let chip = &self.chips[ci];
        if chip.stopped.is_some()
            || chip
                .last
                .as_ref()
                .is_some_and(|(t, _)| now.duration_since(*t) < max_age)
        {
            return;
        }
        let (found, presence, board) = (
            chip.found.clone(),
            chip.presence.clone(),
            self.board.clone(),
        );
        let clock = Arc::clone(&self.clock);
        let r = self.lpc[usize::from(found.slot)].hold(&*clock, HOLD_WAIT, |io| {
            read::round(io, &found, &presence, &board)
        });
        match r {
            Ok(round) => {
                let chip = &mut self.chips[ci];
                chip.wrong = 0;
                for &n in &chip.presence.maybe {
                    let fan = round
                        .fans
                        .iter()
                        .any(|f| f.n == n && f.rpm.is_some_and(|r| r > 0));
                    let now = round.outputs.iter().find(|o| o.n == n).and_then(|o| o.now);
                    let first = now.map(|v| *chip.first_now.entry(n).or_insert(v));
                    if (fan || now != first) && !chip.shown.contains(&n) {
                        chip.shown.push(n);
                    }
                }
                chip.seq += 1;
                chip.last = Some((self.clock.now(), round));
            }
            Err(
                LpcError::Busy
                | LpcError::Echo(_)
                | LpcError::Failed(_)
                | LpcError::NotSaved(_)
                | LpcError::ReadBack { .. }
                | LpcError::NotDriven(_)
                | LpcError::Engine { .. }
                | LpcError::Written(_)
                | LpcError::TakenBack,
            ) => {}
            Err(LpcError::Wrong(why)) => self.wrong_answer(ci, why),
            Err(e @ LpcError::Denied(_)) => {
                let key = self.chips[ci].key();
                let taken = self.kept.keys().any(|(id, base, _)| *id == key.1 && *base == self.chips[ci].found.base);
                let why = if taken { format!("{e}.") } else { format!("{e}. {BOARD_KEEPS}") };
                self.stop_chip(ci, why)
            }
            Err(e @ LpcError::Refused(_)) => self.stop_chip(ci, e.to_string()),
        }
    }

    fn stop_chip(&mut self, ci: usize, why: String) {
        let chip = &mut self.chips[ci];
        tracing::warn!(
            "motherboard: {} is no longer read: {why}",
            chip.found.chip.name
        );
        lock(&self.session).stopped.insert(chip.key(), why.clone());
        chip.stopped = Some(why);
    }

    /// A vendor id that stopped reading (4.1.1, section 5, the lead's decision).
    fn wrong_answer(&mut self, ci: usize, why: String) {
        let chip = &self.chips[ci];
        let (found, key) = (chip.found.clone(), chip.key());
        let lock_chip =
            found.chip.layout == Layout::Classic && found.chip.lock_bit && !found.found_unlocked;
        if lock_chip {
            let before = lock(&self.session).relocks.get(&key).copied().unwrap_or(0);
            let clear = before < 2;
            let clock = Arc::clone(&self.clock);
            let r = self.lpc[usize::from(found.slot)].hold(&*clock, HOLD_WAIT, |io| {
                detect::relock_check(io, &found, clear)
            });
            if let Ok(true) = r {
                lock(&self.session).relocks.insert(key, before + 1);
                if clear {
                    let note = format!(
                        "The board's firmware locked the hardware monitor again (register 0x28 bit 4); Candela unlocked it ({} of 2 this session)",
                        before + 1
                    );
                    tracing::warn!("motherboard: {}: {note}", found.chip.name);
                    let chip = &mut self.chips[ci];
                    chip.notes.push(note);
                    chip.wrong = 0;
                } else {
                    self.stop_chip(
                        ci,
                        "the board's firmware keeps locking the hardware monitor (register 0x28 bit 4 set a third time)".into(),
                    );
                }
                return;
            }
        }
        let chip = &mut self.chips[ci];
        chip.wrong += 1;
        if chip.wrong >= 3 {
            self.stop_chip(ci, format!("{why}, three rounds in a row"));
        }
    }

    /// What 10.1 shows about chip `ci`: [`ChipState::details`], and on the EC
    /// layout each header whose manual bit reads set while Candela doesn't hold it
    /// (open question 51).
    pub(crate) fn details(&self, ci: usize) -> Vec<String> {
        let chip = &self.chips[ci];
        let mut out = chip.details();
        if chip.found.chip.layout != Layout::Ec {
            return out;
        }
        if chip.engine_note.is_some()
            && let Some(text) = lock(&self.session)
                .silent
                .get(&chip.key())
                .and_then(|s| s.attention.clone())
        {
            out.push(text);
        }
        let gate = &self.lpc[usize::from(chip.found.slot)].gate;
        if let Some((_, round)) = &chip.last {
            for o in &round.outputs {
                if o.manual == Some(true) && gate.armed(o.n).is_none() {
                    let name = chip
                        .headers
                        .iter()
                        .find(|h| h.n == o.n)
                        .map_or_else(|| format!("Fan {}", o.n), |h| h.name.clone());
                    out.push(format!("{name}: set by another program"));
                }
            }
        }
        out
    }

    /// Whether chip `ci`'s last round still is the present.
    pub(crate) fn is_current(&self, ci: usize) -> bool {
        let chip = &self.chips[ci];
        chip.stopped.is_none()
            && chip
                .last
                .as_ref()
                .is_some_and(|(t, _)| self.clock.now().duration_since(*t) <= STALE)
    }

    /// What the device needs to know of its headers, from the last round; without
    /// speeds when that round is old.
    pub(crate) fn snapshot(&self, ci: usize) -> Option<Snapshot> {
        let chip = &self.chips[ci];
        let (_, round) = chip.last.as_ref()?;
        let current = self.is_current(ci);
        let headers = chip
            .headers
            .iter()
            .map(|h| {
                let out = round.outputs.iter().find(|o| o.n == h.n);
                // The EC layout: the command is watched, not the duty now (open
                // question 48).
                let now = if chip.ec_map.is_some() {
                    out.and_then(|o| o.command)
                } else {
                    out.and_then(|o| o.now)
                };
                (
                    h.n,
                    HeaderNow {
                        rpm: round
                            .fans
                            .iter()
                            .find(|f| current && f.n == h.n)
                            .and_then(|f| f.rpm),
                        now,
                        manual: out.and_then(|o| o.manual),
                    },
                )
            })
            .collect();
        Some(Snapshot {
            seq: chip.seq,
            headers,
        })
    }

    /// 7.3: takes header `header` of chip `ci` over at `duty`, its bytes saved first.
    pub(crate) fn take_over(
        &mut self,
        ci: usize,
        header: u8,
        duty: u8,
        lowest: u8,
    ) -> Result<TakeResult, LpcError> {
        let Some(file) = self.records.clone() else {
            return Err(LpcError::NotSaved(
                "the service didn't say where to keep the header's settings".into(),
            ));
        };
        let chip = &self.chips[ci];
        if let Some(why) = &chip.no_control {
            return Err(LpcError::NotDriven(why.clone()));
        }
        if chip.presence.refused.contains(&header) {
            return Err(LpcError::NotDriven(control::not_following(header)));
        }
        let found = chip.found.clone();
        let ec = match (found.chip.layout, chip.ec_map) {
            (Layout::Ec, Some(map)) => {
                if let Some(why) = &chip.engine_note {
                    return Err(LpcError::NotDriven(why.clone()));
                }
                let customer = chip.identity.customer.unwrap_or_default();
                Some((map, customer))
            }
            (Layout::Ec, None) => {
                return Err(LpcError::NotDriven(
                    "Candela doesn't drive this board's fan engine".into(),
                ));
            }
            _ => None,
        };
        if ec.is_some() {
            // Open question 47 point 8: after an open (so after every resume), a
            // header is taken only after a reading round, from the bit read then.
            if self.chips[ci].last.is_none() {
                self.refresh(ci, Duration::ZERO);
            }
            if self.chips[ci].last.is_none() {
                return Err(LpcError::Engine {
                    what: Engine::NotRead,
                    written: false,
                });
            }
        }
        let existing = file
            .find(found.id, found.base, header, None)
            .map_err(|e| LpcError::NotSaved(format!("{e}; nothing was written")))?
            .or_else(|| self.kept.get(&(found.id, found.base, header)).cloned());
        let mut bios = true;
        let mut created = false;
        let mut made = None;
        let board = self.board.clone();
        let mut decide = |read: Saved, manual: bool| -> Result<Saved, String> {
            if manual && let Some(r) = &existing {
                bios = r.bios;
                made = Some(r.clone());
                return Ok(r.saved);
            }
            bios = !manual;
            if manual {
                tracing::warn!(
                    "motherboard: {} header {header} is in manual mode already: the BIOS's setting isn't known; Candela saves what is there",
                    found.chip.name
                );
            }
            let record = Record {
                chip: found.chip.name.to_string(),
                id: found.id,
                base: found.base,
                header,
                saved: read,
                bios: !manual,
                lowest,
                device: None,
                slot: Some(found.slot),
                board: matches!(read, Saved::Ec { .. }).then(|| board.clone()),
            };
            file.put(record.clone())?;
            made = Some(record);
            // A parked header whose bit reads clear now (the board took it back) is
            // saved afresh too: if this step then writes nothing, the record goes
            // and the header is let go of, as the board holds it.
            created = true;
            Ok(read)
        };
        let clock = Arc::clone(&self.clock);
        let taken = self.lpc[usize::from(found.slot)].hold(&*clock, HOLD_WAIT, |io| {
            match (found.chip.ite, ec) {
                (_, Some((map, customer))) => control::ec_take_over(
                    io,
                    found.base,
                    map,
                    customer,
                    header - 1,
                    duty,
                    lowest,
                    &mut decide,
                ),
                (Some(parts), None) => control::ite_take_over(
                    io,
                    found.base,
                    &parts,
                    header,
                    duty,
                    lowest,
                    &mut decide,
                ),
                (None, None) => {
                    control::nuvoton_take_over(io, found.base, header, duty, lowest, &mut decide)
                }
            }
        });
        // Any error not marked as written (a transaction that wrote nothing, a port
        // error before the first write, a refused arm): the header is as it was.
        // A record this step made goes, and the header is let go of (a parked one
        // the board took back included: the device frees its slot); nothing is
        // sent for it. One Candela held before and still manual (its record kept)
        // stays armed, or its hand-back couldn't go out.
        if let Err(e) = &taken
            && created
            && !matches!(
                e,
                LpcError::ReadBack { .. } | LpcError::Engine { written: true, .. } | LpcError::Written(_)
            )
        {
            self.lpc[usize::from(found.slot)].gate.disarm(header);
            self.kept.remove(&(found.id, found.base, header));
            if let Ok(Some(r)) = file.find(found.id, found.base, header, None) {
                let _ = file.remove(&r);
            }
        } else if let Some(r) = made
            && self.lpc[usize::from(found.slot)].gate.armed(header).is_some()
        {
            self.kept.insert((found.id, found.base, header), r);
        }
        self.engine_failed(ci, &taken);
        let taken: Taken = match taken {
            Ok(t) => t,
            // A write that didn't read back (open question 42), a transaction
            // that may have changed the channel (7.3.3.1, the rejection of W6
            // among them), or any other error after the first write: the header
            // is armed and its bytes are on disk, so the device hands it back.
            Err(
                e @ (LpcError::ReadBack { .. }
                | LpcError::Engine { written: true, .. }
                | LpcError::Written(_)),
            ) => {
                return Ok(TakeResult {
                    bios,
                    now: None,
                    manual: None,
                    read_back: Some(e.to_string()),
                });
            }
            Err(e) => return Err(e),
        };
        Ok(TakeResult {
            bios,
            now: taken.now,
            manual: taken.manual,
            read_back: None,
        })
    }

    /// 7.4: a new duty.
    pub(crate) fn set_duty(&mut self, ci: usize, header: u8, duty: u8) -> Result<(), LpcError> {
        let found = self.chips[ci].found.clone();
        let ec = found.chip.layout == Layout::Ec;
        if ec && let Some(why) = &self.chips[ci].engine_note {
            return Err(LpcError::NotDriven(why.clone()));
        }
        let clock = Arc::clone(&self.clock);
        let r = self.lpc[usize::from(found.slot)].hold(&*clock, HOLD_WAIT, |io| {
            match found.chip.ite {
                _ if ec => control::ec_set(io, found.base, header - 1, duty),
                Some(parts) => control::ite_set(io, found.base, &parts, header, duty),
                None => control::nuvoton_set(io, found.base, header, duty),
            }
        });
        self.engine_failed(ci, &r);
        r
    }

    /// Before a hand-back on a chip no longer read: clears the lock the firmware may
    /// have set, or the header would stay at Candela's last duty.
    fn unlock_stopped(&mut self, ci: usize) -> Result<(), String> {
        let chip = &self.chips[ci];
        let found = chip.found.clone();
        if chip.stopped.is_none()
            || found.chip.layout != Layout::Classic
            || !found.chip.lock_bit
            || found.found_unlocked
        {
            return Ok(());
        }
        let clock = Arc::clone(&self.clock);
        self.lpc[usize::from(found.slot)]
            .hold(&*clock, HOLD_WAIT, |io| {
                detect::relock_check(io, &found, true)
            })
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// The saved setting of header `header` of chip `ci`: from the file, or what
    /// this session kept when the file can't be read or lost it.
    fn saved_record(&self, ci: usize, header: u8) -> Result<Record, String> {
        let found = &self.chips[ci].found;
        let key = (found.id, found.base, header);
        let from_file = match &self.records {
            Some(file) => file.find(found.id, found.base, header, None),
            None => Err("no saved setting to hand back".into()),
        };
        match (from_file, self.kept.get(&key)) {
            (Ok(Some(r)), _) => Ok(r),
            (_, Some(r)) => Ok(r.clone()),
            (Ok(None), None) => Err("its saved setting isn't on disk any more".into()),
            (Err(e), None) => Err(e),
        }
    }

    /// Whether Candela still holds header `header` of chip `ci`: armed, its saved
    /// setting kept.
    pub(crate) fn held(&self, ci: usize, header: u8) -> bool {
        let slot = usize::from(self.chips[ci].found.slot);
        self.lpc[slot].gate.armed(header).is_some() && self.saved_record(ci, header).is_ok()
    }

    /// 7.5 with its retries (with `retry`) and failure path; the record goes when it
    /// worked.
    pub(crate) fn hand_back(&mut self, ci: usize, header: u8, retry: bool) -> Result<(), Failure> {
        let rec = match self.saved_record(ci, header) {
            Ok(rec) => rec,
            // Nothing to give back: full speed rather than the last duty.
            Err(e) => {
                let full = self.full_speed(ci, header);
                return Err(Failure::new(
                    device::failed_message(&e, full.clone()),
                    full.is_ok(),
                ));
            }
        };
        let clock = self.clock();
        let start = clock.now();
        // 7.5's retries, as `device::retry`; but a try that met a fan engine that
        // doesn't answer (or holds a change pending) ends them: it won't answer
        // within 10 s, and a stop or a sleep isn't held up 10 s per header. Its
        // record stays for the next start's rescue. Any other error (a busy mutex,
        // a rejection) is retried for the 10 s.
        let result = loop {
            let (e, silent) = match self.unlock_stopped(ci) {
                Err(e) => (e, false),
                Ok(()) => match self.hand_back_step(ci, header, rec.saved) {
                    Ok(()) => break Ok(()),
                    Err(e) => {
                        let silent = matches!(e, LpcError::Engine { what, .. } if what.silent());
                        (e.to_string(), silent)
                    }
                },
            };
            if !retry || silent || clock.now().duration_since(start) >= device::RETRY_FOR {
                break Err(e);
            }
            clock.sleep(device::RETRY_EVERY);
        };
        match result {
            Ok(()) => {
                let found = &self.chips[ci].found;
                self.kept.remove(&(found.id, found.base, header));
                // The header is the board's again; a record left on disk is found
                // automatic at the next start and dropped then.
                if let Some(Err(e)) = self.records.as_ref().map(|f| f.remove(&rec)) {
                    tracing::warn!("motherboard fans: header {header} was handed back, but {e}");
                }
                Ok(())
            }
            Err(e) => {
                let _ = self.unlock_stopped(ci);
                let full = self.full_speed(ci, header);
                Err(Failure::new(
                    device::failed_message(&e, full.clone()),
                    full.is_ok(),
                ))
            }
        }
    }
}

#[cfg(test)]
impl Board {
    /// As if the mutex had been busy for one port pair at the last look.
    pub(crate) fn set_busy(&mut self) {
        self.busy = Some(self.clock.now());
    }

    /// One hold on port pair `slot`, for the tests.
    pub(crate) fn hold<T>(
        &mut self,
        slot: u8,
        f: impl FnOnce(&mut super::lpc::Io<'_>) -> super::lpc::LpcResult<T>,
    ) -> super::lpc::LpcResult<T> {
        let clock = Arc::clone(&self.clock);
        self.lpc[usize::from(slot)].hold(&*clock, HOLD_WAIT, f)
    }

    pub(crate) fn gate(&self, slot: u8) -> &super::gate::Gate {
        &self.lpc[usize::from(slot)].gate
    }
}

/// Review point 4: told once when the fan engine stops answering while Candela
/// has headers (`held`, their names).
fn engine_attention(held: &[&str]) -> String {
    let names = match held {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    format!(
        "The board's fan engine stopped answering: {names} stay at their last speed. Put the PC to sleep and wake it, or restart it, to give them back to the board."
    )
}

/// Open question 49's words for the user, after the fan engine stopped answering.
pub(crate) const ENGINE_SILENT: &str = "Until the PC sleeps or Candela restarts, Candela sends the fan engine only hand-backs. On 800-series MSI boards a sleep and wake gives the headers back; a restart of the PC probably does too";

/// Converts an access failure into what the service understands.
fn device_error(e: LpcError) -> DeviceError {
    match e {
        LpcError::Busy => DeviceError::Timeout,
        LpcError::Wrong(w) => DeviceError::Protocol(w),
        LpcError::NotDriven(why) => DeviceError::Unsupported(why),
        other => DeviceError::Io(other.to_string()),
    }
}

/// Opens the shared board again: the board and whether it was opened just now.
pub(crate) type Opener = Box<dyn FnMut() -> Result<(Arc<Mutex<Board>>, bool), String> + Send>;

/// One chip of a shared [`Board`] as a fan device's backend.
pub(crate) struct LpcBackend {
    /// `None` while let go of ([`Backend::close`]): the modules unload when no one
    /// else holds the board.
    board: Option<Arc<Mutex<Board>>>,
    key: (u8, u16),
    info: ChipInfo,
    headers: Vec<Header>,
    clock: Arc<dyn Clock>,
    opener: Opener,
    /// The header whose last new duty the fan engine didn't take, and why
    /// ([`Backend::undone`]).
    undone: Option<(u8, String)>,
    /// The header whose manual bit read clear before its last new duty
    /// ([`Backend::taken_back`]).
    taken_back: Option<u8>,
    /// The header whose last take-over failed with Candela no longer holding it
    /// ([`Backend::let_go`]).
    let_go: Option<u8>,
}

impl LpcBackend {
    /// The backend of chip `ci` of `board`, or why its headers aren't driven.
    pub(crate) fn new(board: Arc<Mutex<Board>>, ci: usize, opener: Opener) -> Result<Self, String> {
        let b = lock(&board);
        let chip = &b.chips[ci];
        if let Drive::No(why) = chip.found.chip.drive {
            return Err(format!("{}: {why}", chip.found.chip.name));
        }
        if let Some(why) = &chip.no_control {
            return Err(format!("{}: {why}", chip.found.chip.name));
        }
        let info = ChipInfo {
            name: chip.found.chip.name.to_string(),
            maker: chip.found.chip.maker.to_string(),
            key: format!("{:04x}", chip.found.base),
            location: format!(
                "Super I/O at 0x{:02X}, hardware monitor at 0x{:04X}",
                chip.found.port(),
                chip.found.base
            ),
            details: b.details(ci),
            // The EC layout's command register is watched like ITE's duty
            // register (open question 48).
            watch: if chip.found.chip.ite.is_some() || chip.ec_map.is_some() {
                Watch::DutyRegister
            } else {
                Watch::DutyNow
            },
        };
        let headers = chip
            .headers
            .iter()
            .filter(|h| !chip.presence.refused.contains(&h.n))
            .cloned()
            .collect();
        let (key, clock) = (chip.key(), b.clock());
        drop(b);
        Ok(Self {
            board: Some(board),
            key,
            info,
            headers,
            clock,
            opener,
            undone: None,
            taken_back: None,
            let_go: None,
        })
    }

    fn with<T>(
        &mut self,
        f: impl FnOnce(&mut Board, usize) -> Result<T, DeviceError>,
    ) -> Result<T, DeviceError> {
        self.with_any(|b, ci| match &b.chips[ci].stopped {
            Some(why) => Err(DeviceError::Unsupported(format!(
                "the chip is no longer read: {why}"
            ))),
            None => f(b, ci),
        })
    }

    fn hand_back_with(&mut self, header: u8, retry: bool) -> Result<(), Failure> {
        let mut failure = None;
        let r = self.with_any(|b, ci| {
            b.hand_back(ci, header, retry).map_err(|f| {
                let e = DeviceError::Io(f.text.clone());
                failure = Some(f);
                e
            })
        });
        match (r, failure) {
            (Ok(()), _) => Ok(()),
            (Err(_), Some(f)) => Err(f),
            (Err(e), None) => Err(Failure::new(e.to_string(), false)),
        }
    }

    /// [`Self::with`], also for a chip no longer read.
    fn with_any<T>(
        &mut self,
        f: impl FnOnce(&mut Board, usize) -> Result<T, DeviceError>,
    ) -> Result<T, DeviceError> {
        let Some(board) = &self.board else {
            return Err(DeviceError::Io("the motherboard's chip isn't open".into()));
        };
        let mut b = lock(board);
        let Some(ci) = b.find(self.key) else {
            return Err(DeviceError::Io("the chip wasn't found again".into()));
        };
        f(&mut b, ci)
    }
}

impl Backend for LpcBackend {
    fn chip(&self) -> ChipInfo {
        let mut info = self.info.clone();
        if let Some(board) = &self.board {
            let b = lock(board);
            if let Some(ci) = b.find(self.key) {
                info.details = b.details(ci);
            }
        }
        info
    }

    fn all_headers(&self) -> Vec<Header> {
        self.headers.clone()
    }

    fn headers(&self) -> Vec<Header> {
        if let Some(board) = &self.board {
            let b = lock(board);
            if let Some(ci) = b.find(self.key) {
                return b.chips[ci].driven();
            }
        }
        self.headers.clone()
    }

    fn snapshot(&mut self, fresh: bool, _managed: &[u8]) -> Option<Snapshot> {
        let board = self.board.as_ref()?;
        let mut b = lock(board);
        let ci = b.find(self.key)?;
        if fresh && !crate::pawnio_cpu::KERNEL_PAUSED.load(std::sync::atomic::Ordering::SeqCst) {
            b.refresh(ci, ROUND_AGE);
        }
        b.snapshot(ci)
    }

    fn take_over(&mut self, header: u8, duty: u8, lowest: u8) -> Result<TakeResult, DeviceError> {
        let mut let_go = false;
        let r = self.with(|b, ci| {
            b.take_over(ci, header, duty, lowest).map_err(|e| {
                let slot = usize::from(b.chips[ci].found.slot);
                let_go = b.lpc[slot].gate.armed(header).is_none();
                device_error(e)
            })
        });
        self.let_go = let_go.then_some(header);
        r
    }

    fn let_go(&mut self, header: u8) -> bool {
        self.let_go.take() == Some(header)
    }

    fn set_duty(&mut self, header: u8, duty: u8) -> Result<(), DeviceError> {
        let (mut undone, mut taken_back) = (None, false);
        let r = self.with(|b, ci| {
            b.set_duty(ci, header, duty).map_err(|e| {
                // A transaction that may have changed the channel and wasn't taken
                // (rejected three times among them), or another error after its
                // first write: the header goes back.
                if matches!(e, LpcError::Engine { written: true, .. } | LpcError::Written(_)) {
                    undone = Some(e.to_string());
                }
                taken_back = e == LpcError::TakenBack;
                device_error(e)
            })
        });
        self.undone = undone.map(|why| (header, why));
        self.taken_back = taken_back.then_some(header);
        r
    }

    fn taken_back(&mut self, header: u8) -> bool {
        self.taken_back.take() == Some(header)
    }

    fn undone(&mut self, header: u8) -> Option<String> {
        self.undone
            .take()
            .filter(|(h, _)| *h == header)
            .map(|(_, why)| why)
    }

    fn hand_back(&mut self, header: u8) -> Result<(), Failure> {
        self.hand_back_with(header, true)
    }

    fn hand_back_once(&mut self, header: u8) -> Result<(), Failure> {
        self.hand_back_with(header, false)
    }

    fn held(&mut self, header: u8) -> bool {
        self.with_any(|b, ci| Ok(b.held(ci, header))).unwrap_or(false)
    }

    fn stopped(&self) -> Option<String> {
        let b = lock(self.board.as_ref()?);
        b.find(self.key).and_then(|ci| b.chips[ci].stopped.clone())
    }

    fn reopen(&mut self) -> Result<(), DeviceError> {
        let (board, fresh) = match &self.board {
            Some(b) => (Arc::clone(b), false),
            None => (self.opener)().map_err(DeviceError::Io)?,
        };
        self.board = Some(Arc::clone(&board));
        let mut b = lock(&board);
        if !fresh {
            b.reopen_chip(self.key);
        }
        if b.find(self.key).is_none() {
            return Err(DeviceError::Io(format!(
                "{} wasn't found again",
                self.info.name
            )));
        }
        Ok(())
    }

    fn close(&mut self) {
        self.board = None;
    }

    fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.clock)
    }
}

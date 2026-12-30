//! The allow-list. Everything this driver sends, reads included, passes
//! [`Session::check`] in [`Port::send`], the only place it reaches the bus; what
//! the gate doesn't know is refused before anything goes out. What it lets
//! through is sections 6 and 7 of docs/protocols/dram-lighting.md, as far as this
//! version uses them, and nothing else:
//!
//! - **Reads that identify** (6.1): the slot search at 0x50-0x57 (DDR4: command
//!   0x02; DDR5: the hub's registers 0x00, 0x01 and 0x0B), the ENE presence and
//!   signature reads at the DDR4 list addresses and at 0x70 plus the HID of a hub
//!   that answered (DDR5), the Xtreem signature at its list, Kingston's identity
//!   and model words at the addresses of filled slots, and at 0x27 the HyperX
//!   chip's receive byte and its reads of 0xA0-0xAF: each only when the memory
//!   table named a maker of that family and the user turned the family on
//!   ([`Rules`]). On a DDR4 board nothing at all goes to 0x77 unless every filled
//!   slot holds an ENE maker's stick (section 11, third check); nothing goes to
//!   0x27, 0x39-0x3C or 0x77 on a board that names Crucial, Micron or Patriot or
//!   leaves a slot's maker empty, and nothing ever to 0x20-0x23 (section 14,
//!   question 46).
//! - **ENE pointer reads** of the version, the "Micron" check and the LED count,
//!   only where the presence and signature reads were answered in this epoch, on
//!   DDR4 and DDR5 alike (section 14, question 31), and at 0x77 only on the way to
//!   the move, as a pointer write there reaches every stick still waiting. The gate
//!   takes those answers from the replies itself ([`Port::send`]); the search
//!   can't set them (question 35).
//! - **Writes**, only to sticks whose identity test passed in this session since
//!   the last wake-up or abandoned mutex, after the gate saw their signature: the direct-mode and apply registers with
//!   the values of 6.4 (the apply only ever 0x01), the colour registers of the
//!   stick's own layout, and on DDR5 sticks the effect, speed and direction bytes.
//!   Every data byte comes with its pointer write in the same hold of the bus.
//! - **Corsair DDR4 sticks** (2.9), only at 0x58 plus the slot of a stick the
//!   sources call Corsair's, on a DDR4 board: the two signature reads; once they
//!   fitted, the information block as one hold (its two writes only move the
//!   chip's read position); once that named a known product with protocol 4 or
//!   newer, whole frames of exactly that product's length. A stick with another
//!   identity, or one that stopped answering, gets nothing more ([`Session::shut`]).
//! - **Kingston FURY sticks** (2.4, 7.3), at 0x58 plus the slot (DDR4) or 0x60
//!   plus the HID (DDR5), only after the gate saw the five identity words answered
//!   there in this epoch ([`Session::verify`]), and only from the stick's own port:
//!   reads of the effect, the brightness and the colours; writes of the begin and
//!   end values to 0x08, and inside an open bracket 0x09 = 0x10 (or the start
//!   value the gate kept once the whole start state was read,
//!   [`Session::keep_start`], when that one doesn't lock the stick), 0x20 up to 100
//!   and the colour registers of the stick's LEDs ([`State::check_kingston`]). A
//!   begin only where no bracket is open; after an end that got no reply, only the
//!   end again until it goes through or the epoch ends; a shut stick only its one
//!   end, while its bracket and its mark are of this epoch.
//! - **The HyperX chip** (2.5, 7.4) at 0x27, on a DDR4 board of Kingston sticks
//!   with at most four slots where no Kingston chip answered
//!   ([`Session::allow_hyperx`]), only after 0xA0-0xAF each answered its own number
//!   in this epoch: 0xE1 with 0x01, 0x02 or 0x03, 0xE5 = 0x21, the colour and
//!   brightness registers of the present sticks' blocks, and for the hand-back
//!   0xE3 = 0x05, 0xD1 = 0x07 and 0xD2 = 0xD0 ([`State::check_hyperx`]).
//! - **The ENE address move** (2.3.3), only at 0x77 on a DDR4 board, only while
//!   the move is allowed, only after 0x77 passed the full identity test with a
//!   memory version and, in this very round, the presence and signature reads; only
//!   as the four writes of 13 G6, one round per hold, with a slot from 0 to 7 and a
//!   target in the list other than 0x77, 0x4F, 0x66 and 0x67.
//!
//! When the SMBus mutex comes from a program that ended holding it (7.5), the hold
//! that took it writes nothing ([`Port::send`]), every identity mark is spent, the
//! search may only test the sticks it found before, and nothing is moved (how
//! Candela reads 7.5: section 14, question 20).
//!
//! Nothing ever goes to 0x78 and above or to 0x20-0x23, to the SPDs or hubs as a
//! write, to Kingston's sync registers 0x0B and 0x27 or any effect value, and no
//! quick write exists in [`Op`] at all. Section 11 lists what never may go out; the
//! tests try each row.

use super::protocol::{self as p, CorsairLine, Generation};
use crate::bus::{HoldError, Op, Reply, SharedBus};
use crate::corsair_dram;
use crate::ene::{CMD_POINTER, CMD_READ, CMD_WRITE, CMD_WRITE_BLOCK};
use candela_core::{DeviceError, DeviceResult};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// The board's memory, as the memory table or the kernel's SPD files say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Memory {
    Ddr4,
    Ddr5,
}

/// A stick whose identity test passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chip {
    EneDdr4 { generation: Generation, leds: usize },
    EneDdr5 { leds: usize },
    Xtreem,
    /// A Corsair DDR4 stick with protocol 4 or newer (2.9.3).
    CorsairDdr4 { line: &'static CorsairLine },
    /// A Kingston FURY stick whose model byte is in 2.4's table (`ddr5`: at 0x60
    /// plus the HID, 12 LEDs; otherwise at 0x58 plus the slot, 10 LEDs).
    Kingston { ddr5: bool, model: u8 },
    /// The HyperX chip at 0x27 (2.5). Bit n of `blocks`: the stick whose SPD
    /// answers at 0x50 + n is there, and block n is its.
    Hyperx { blocks: u8 },
}

/// What detection may do on this board, fixed before its first request: from the
/// memory table (or the kernel's SPD files) and the user's switches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rules {
    pub board: Option<Memory>,
    /// The slot search of 7.1.1.
    pub slot_search: bool,
    /// ENE DDR4 identity tests at the list addresses (7.1.4).
    pub ene_ddr4: bool,
    /// The ENE address move, with every condition that doesn't change per round.
    pub ene_move: bool,
    /// Anything at all at 0x77 on a DDR4 board: every filled slot holds an ENE
    /// maker's stick (section 11, third check). Another maker's stick waiting there
    /// can lock the bus at a receive byte.
    pub power_on: bool,
    /// Xtreem identity at its list addresses.
    pub xtreem: bool,
    /// Kingston's identity words at the filled slots [`Session::allow_kingston`]
    /// names (7.1.5).
    pub kingston: bool,
    /// The HyperX chip at 0x27 (7.1.6): a DDR4 board where every filled slot names
    /// Kingston alone. Its test still waits for [`Session::allow_hyperx`].
    pub hyperx: bool,
    /// Corsair DDR4 identity at 0x58 plus the slots [`Session::allow_corsair`] names.
    pub corsair: bool,
    /// Nothing at 0x27 and 0x77: the board names Crucial, Micron or Patriot, or a
    /// filled slot's maker isn't named (section 14, question 46).
    pub left_out: bool,
}

/// Who sends: detection (every address its rules allow) or one stick's device
/// (only its own address, never the move).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    Detect,
    Stick(u8),
}

/// What a chip answered to the signature reads, as the gate saw the replies, in
/// one epoch (section 14, question 35).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Seen {
    epoch: u64,
    /// A receive byte, or a read of command 0x00, was answered (6.3 step 1).
    presence: bool,
    /// Bit n: ENE command 0xA0 + n answered 0x0n, since the last wrong answer.
    ene: u16,
    /// Bit n: Xtreem command 0x90 + n answered 0x10 + n, since the last wrong one.
    xtreem: u32,
    /// Corsair's two signature registers answered one of their values.
    corsair: [bool; 2],
    /// Bits 0 to 3: Kingston's word 0x01 + n answered the n-th letter of "FURY";
    /// bit 4: its model word answered a model of 2.4's table for this board's
    /// memory ([`Seen::kingston_model`]). A failed read (or 0xFFFF) changes
    /// nothing; any other answer spoils them all.
    kingston: u8,
    kingston_model: Option<u8>,
    /// One of Kingston's identity words was asked for here (7.1.6: the reads ran).
    kingston_read: bool,
    /// Bit n: HyperX command 0xA0 + n answered 0xA0 + n, since the last wrong one.
    hyperx: u16,
}

/// Every ENE and Xtreem signature command answered.
const ENE_ALL: u16 = 0xFFFF;
const XTREEM_ALL: u32 = (1 << 17) - 1;
/// Kingston's four letters and its model.
const KINGSTON_ALL: u8 = 0x1F;
/// Every HyperX identity command answered its own number.
const HYPERX_ALL: u16 = 0xFFFF;

impl Seen {
    fn ene(&self) -> bool {
        self.presence && self.ene == ENE_ALL
    }

    fn xtreem(&self) -> bool {
        self.xtreem == XTREEM_ALL
    }

    fn corsair(&self) -> bool {
        self.corsair == [true, true]
    }

    /// Kingston's five identity words answered, with `model` as its model.
    fn kingston(&self, model: u8) -> bool {
        self.kingston == KINGSTON_ALL && self.kingston_model == Some(model)
    }

    fn hyperx(&self) -> bool {
        self.presence && self.hyperx == HYPERX_ALL
    }

    /// Takes in one of Kingston's identity words (`None`: no answer) on a board
    /// of `ddr5` memory or not.
    fn take_word(&mut self, cmd: u8, word: Option<u16>, ddr5: bool) {
        let letter = p::KINGSTON_IDENTITY.iter().position(|(c, _)| *c == cmd);
        if letter.is_none() && cmd != p::KINGSTON_MODEL {
            return;
        }
        self.kingston_read = true;
        // A failed read, or 0xFFFF, may be tried again (7.1.5 step 3).
        let Some(value) = word.and_then(p::kingston_value) else {
            return;
        };
        let fits = match letter {
            Some(n) => value == p::KINGSTON_IDENTITY[n].1,
            None => p::kingston_model(ddr5, value).is_ok(),
        };
        if !fits {
            self.kingston = 0;
            self.kingston_model = None;
            return;
        }
        match letter {
            Some(n) => self.kingston |= 1 << n,
            None => {
                self.kingston |= 1 << 4;
                self.kingston_model = Some(value);
            }
        }
    }

    /// Takes in one request and its byte (`None`: no answer).
    fn take(&mut self, op: &Op, byte: Option<u8>) {
        let cmd = match op {
            Op::ReadByte { .. } => {
                self.presence = byte.is_some();
                return;
            }
            Op::ReadByteData { cmd, .. } => *cmd,
            _ => return,
        };
        if cmd == 0x00 {
            self.presence = byte.is_some();
        }
        if p::ENE_SIGNATURE.contains(&cmd) {
            if byte == Some(p::ene_answer(cmd)) {
                self.ene |= 1 << (cmd - 0xA0);
            } else {
                self.ene = 0;
            }
        }
        if p::XTREEM_SIGNATURE.contains(&cmd) {
            if byte == Some(p::xtreem_answer(cmd)) {
                self.xtreem |= 1 << (cmd - 0x90);
            } else {
                self.xtreem = 0;
            }
        }
        if cmd == corsair_dram::REG_ID_A {
            self.corsair[0] = byte.is_some_and(|b| corsair_dram::ID_A.contains(&b));
        }
        if cmd == corsair_dram::REG_ID_B {
            self.corsair[1] = byte.is_some_and(|b| corsair_dram::ID_B.contains(&b));
        }
        if p::ENE_SIGNATURE.contains(&cmd) {
            if byte == Some(cmd) {
                self.hyperx |= 1 << (cmd - 0xA0);
            } else {
                self.hyperx = 0;
            }
        }
    }
}

/// The effect each Kingston stick held when Candela first read its whole state
/// since the service started, by address, as the gate saw it answered
/// ([`Session::keep_start`]): the one value besides 0x10 its effect register may
/// be written back to (2.4.6). Kept over searches, as the sticks' own states are.
#[derive(Clone, Default)]
pub(crate) struct Starts(Arc<Mutex<BTreeMap<u8, u8>>>);

impl Starts {
    fn all(&self) -> MutexGuard<'_, BTreeMap<u8, u8>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn get(&self, addr: u8) -> Option<u8> {
        self.all().get(&addr).copied()
    }

    fn keep(&self, addr: u8, effect: u8) {
        self.all().entry(addr).or_insert(effect);
    }
}

/// Where a Kingston stick's bracket stands, as the gate saw the replies (7.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bracket {
    /// The begin went out: colours, effect and brightness may follow, then the end.
    Open,
    /// An end got no reply: it may have arrived or not, so the end goes again
    /// next, and nothing else. (A begin without a reply opens nothing: it may be
    /// tried again, 7.3.)
    EndOwed,
}

#[derive(Default)]
struct State {
    rules: Rules,
    /// 0x70 plus the HID of hubs that answered (or of sticks found earlier in this
    /// boot): where DDR5 identity may run.
    ene_ddr5: BTreeSet<u8>,
    /// Kingston addresses of filled slots: identity words may be read there.
    kingston: BTreeSet<u8>,
    /// 0x58 plus the slot of sticks known to be Corsair DDR4: their identity may be
    /// read there, and nothing else's.
    corsair: BTreeSet<u8>,
    /// Corsair and Kingston sticks that get nothing more, reads included.
    shut: BTreeSet<u8>,
    /// What the signature reads were answered, by address: the gate's own record
    /// of "the signature passed here" (ENE, Xtreem and Corsair).
    seen: BTreeMap<u8, Seen>,
    /// Identity test passed, and in which epoch: `None` once a test failed there
    /// or [`Session::forget`] took it back. The chip stays known.
    verified: BTreeMap<u8, (Chip, Option<u64>)>,
    /// 0x77 passed the full identity test with a memory version (epoch).
    move_ready: Option<u64>,
    /// Where the last search found sticks, for a search that only tests those
    /// again.
    found_before: BTreeSet<u8>,
    /// The bus's count of abandoned mutexes this session has accounted for.
    abandons_seen: u64,
    /// A port of this session met an abandoned mutex.
    abandoned: bool,
    /// The holds this session's ports sent that may have reached the bus
    /// ([`Session::sent`]).
    sent: u64,
    /// The SPD addresses whose slot-search read was answered in this session.
    spds: BTreeSet<u8>,
    /// Kingston sticks whose bracket isn't closed, by address, with the epoch:
    /// colours, effect and brightness go only into an open bracket, and after a
    /// begin or end without a reply only the end.
    brackets: BTreeMap<u8, (Bracket, u64)>,
    /// The effect last answered at each identified Kingston stick, with the epoch:
    /// what [`Session::keep_start`] keeps.
    effects: BTreeMap<u8, (u8, u64)>,
    /// The epoch in which [`Session::allow_hyperx`] opened 0x27's test.
    hyperx_open: Option<u64>,
    /// See [`Starts`].
    starts: Starts,
}

/// One search's (and its sticks') view of the bus: the rules, and what passed
/// which test. Shared by the detection's [`Port`] and the sticks' ports.
pub(crate) struct Session {
    /// Counts the times the bus's state became unknown: the PC woke up, or the
    /// SMBus mutex came from a program that ended holding it (7.5). Identity marks
    /// from an earlier count don't count.
    epoch: Arc<AtomicU64>,
    state: Mutex<State>,
}

/// Why a request was refused, with the request.
fn refused(op: &Op, why: &str) -> String {
    format!("refused {op:?}: {why}")
}

impl Session {
    /// A session with `rules`, on a bus whose count of abandoned mutexes is
    /// `abandons` now.
    pub(crate) fn new(rules: Rules, epoch: Arc<AtomicU64>, abandons: u64) -> Arc<Self> {
        Arc::new(Self {
            epoch,
            state: Mutex::new(State {
                rules,
                abandons_seen: abandons,
                ..State::default()
            }),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn now(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    /// The bus's count of abandoned mutexes is `count` after a hold: if it rose,
    /// a port took the SMBus mutex from a program that ended holding it. The bus's
    /// state is unknown then, so every identity mark is spent (7.5).
    fn note_abandons(&self, count: u64) -> bool {
        let mut st = self.state();
        let rose = count > st.abandons_seen;
        if rose {
            st.abandons_seen = count;
            st.abandoned = true;
            self.epoch.fetch_add(1, Ordering::AcqRel);
            tracing::warn!(
                "the SMBus mutex came from a program that ended holding it: memory sticks are \
                 identified again before Candela writes to them, and none is moved until Candela restarts"
            );
        }
        rose
    }

    /// Takes in the answers of a hold that went out (`replies`, `None` when it
    /// failed): the signature reads among them make or spoil the marks that open
    /// the pointer reads and [`Session::verify`] (section 14, question 35).
    fn observe(&self, ops: &[Op], replies: Option<&[Reply]>) {
        let now = self.now();
        let mut st = self.state();
        let ddr5 = st.rules.board == Some(Memory::Ddr5);
        for (i, op) in ops.iter().enumerate() {
            let reply = replies.and_then(|r| r.get(i));
            let addr = op.addr();
            match op {
                Op::ReadByte { .. } | Op::ReadByteData { .. } => {
                    let byte = match reply {
                        Some(Reply::Byte(b)) => Some(*b),
                        _ => None,
                    };
                    if p::SPD.contains(&addr) && byte.is_some() {
                        st.spds.insert(addr);
                    }
                    st.seen_now(addr, now).take(op, byte);
                }
                Op::ReadWordData { cmd, .. } => {
                    let word = match reply {
                        Some(Reply::Word(w)) => Some(*w),
                        _ => None,
                    };
                    st.seen_now(addr, now).take_word(*cmd, word, ddr5);
                    let kingston = matches!(st.chip_now(addr, now), Some(Chip::Kingston { .. }));
                    if kingston
                        && *cmd == p::KINGSTON_EFFECT
                        && let Some(effect) = word.and_then(p::kingston_value)
                    {
                        st.effects.insert(addr, (effect, now));
                    }
                }
                Op::WriteByteData { cmd: p::KINGSTON_BRACKET, value, .. }
                    if matches!(st.chip_now(addr, now), Some(Chip::Kingston { .. })) =>
                {
                    // An end that may not have arrived: it goes again next, and
                    // nothing else.
                    match (*value, reply.is_some()) {
                        (p::KINGSTON_BEGIN, true) => {
                            st.brackets.insert(addr, (Bracket::Open, now));
                        }
                        (p::KINGSTON_END, true) => {
                            st.brackets.remove(&addr);
                        }
                        (p::KINGSTON_END, false) => {
                            st.brackets.insert(addr, (Bracket::EndOwed, now));
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    /// Kingston's effects are written back only to the value the gate kept at
    /// each address, in `starts` over the service's life (see [`Starts`]).
    pub(crate) fn share_starts(&self, starts: &Starts) {
        self.state().starts = starts.clone();
    }

    /// The Kingston stick at `addr` read its whole state (2.4.6): the effect the
    /// gate saw it answer last, in this epoch, becomes its start value, unless one
    /// was kept before. Returns the start value, the one its hand-back writes;
    /// `None` when no effect was seen answered.
    pub(crate) fn keep_start(&self, addr: u8) -> Option<u8> {
        let now = self.now();
        let st = self.state();
        if let Some(start) = st.starts.get(addr) {
            return Some(start);
        }
        let (effect, at) = *st.effects.get(&addr)?;
        (at == now).then(|| {
            st.starts.keep(addr, effect);
            effect
        })
    }

    /// Whether a port of this session took the mutex abandoned.
    pub(crate) fn saw_abandoned(&self) -> bool {
        self.state().abandoned
    }

    /// How many holds this session's ports sent that may have reached the bus: every
    /// one but those the gate refused, those that never got the SMBus lock and those
    /// the backend couldn't run (none of which went out). A part of a DDR5 search
    /// tells by it whether it ran (7.1).
    pub(crate) fn sent(&self) -> u64 {
        self.state().sent
    }

    /// The bus's count of abandoned mutexes this session has seen.
    pub(crate) fn abandons(&self) -> u64 {
        self.state().abandons_seen
    }

    /// A DDR5 hub answered at 0x50 + `hid` (or a stick was found there earlier in
    /// this boot): its ENE address may be identified.
    pub(crate) fn allow_ene_ddr5(&self, hid: u8) {
        if hid < 8 && self.state().rules.board == Some(Memory::Ddr5) {
            self.state().ene_ddr5.insert(p::ENE_DDR5_BASE + hid);
        }
    }

    /// A filled slot (DDR4 slot or DDR5 HID `n`): Kingston's identity may be read
    /// at its lighting address, never anything else, and only while the rules
    /// allow Kingston at all.
    pub(crate) fn allow_kingston(&self, n: u8) {
        let mut st = self.state();
        if !st.rules.kingston {
            return;
        }
        let base = match st.rules.board {
            Some(Memory::Ddr4) => p::KINGSTON_DDR4_BASE,
            Some(Memory::Ddr5) => p::KINGSTON_DDR5_BASE,
            None => return,
        };
        if n < 8 {
            st.kingston.insert(base + n);
        }
    }

    /// The stick in slot `n` is a Corsair DDR4 one (2.9.2): its identity may be read.
    pub(crate) fn allow_corsair(&self, n: u8) {
        let mut st = self.state();
        if n < 8 && st.rules.corsair && st.rules.board == Some(Memory::Ddr4) {
            st.corsair.insert(p::CORSAIR_DDR4_BASE + n);
        }
    }

    /// Opens 0x27's test (receive byte, then 0xA0-0xAF) in this epoch, once the
    /// board checks of 7.1.6 hold, in their order: a DDR4 board where every filled
    /// slot names Kingston alone (the rules), no stick at SPD 0x54-0x57 (`slots`
    /// and every SPD read the gate saw answered), and the Kingston-chip reads ran
    /// at every filled slot with none passing. A board where 0x27 was found
    /// before in this run needs only the rules.
    pub(crate) fn allow_hyperx(&self, slots: &[u8]) -> Result<(), String> {
        let now = self.now();
        let mut st = self.state();
        let rules = &st.rules;
        if !rules.hyperx || rules.board != Some(Memory::Ddr4) || rules.left_out {
            return Err("the HyperX chip is looked for only on a DDR4 board where every filled slot names Kingston".into());
        }
        if st.found_before.contains(&p::HYPERX) {
            st.hyperx_open = Some(now);
            return Ok(());
        }
        if slots.is_empty() {
            return Err("no filled slot is known".into());
        }
        if slots.iter().any(|&n| n >= 4) || st.spds.iter().any(|&a| a >= 0x54) {
            return Err(
                "a stick sits at SPD 0x54-0x57, and the HyperX chip drives four slots only, so nothing is sent \
                 to 0x27"
                    .into(),
            );
        }
        for &n in slots {
            let addr = p::KINGSTON_DDR4_BASE + n;
            if !st.kingston.contains(&addr) {
                return Err(format!("Kingston's chip wasn't looked for at 0x{addr:02X}"));
            }
            let seen = st.seen.get(&addr).filter(|s| s.epoch == now);
            if !seen.is_some_and(|s| s.kingston_read) {
                return Err(format!("Kingston's identity wasn't read at 0x{addr:02X}"));
            }
        }
        if st
            .verified
            .values()
            .any(|(chip, at)| *at == Some(now) && matches!(chip, Chip::Kingston { .. }))
        {
            return Err("a Kingston chip answered at a slot: a kit doesn't carry both chips".into());
        }
        st.hyperx_open = Some(now);
        Ok(())
    }

    /// Tests: Corsair's signature as if the gate had seen it answered at `addr`.
    #[cfg(test)]
    pub(crate) fn sign_corsair(&self, addr: u8) {
        self.mark(addr, |s| s.corsair = [true, true]);
    }

    #[cfg(test)]
    fn mark(&self, addr: u8, f: impl FnOnce(&mut Seen)) {
        let now = self.now();
        f(self.state().seen_now(addr, now));
    }

    /// Tests: 0x27's test opened in this epoch, without [`Session::allow_hyperx`]'s
    /// board checks, so that a test can show what the gate's other rules refuse.
    #[cfg(test)]
    pub(crate) fn open_hyperx(&self) {
        let now = self.now();
        self.state().hyperx_open = Some(now);
    }

    /// Tests: Kingston's identity words as if the gate had seen them answered at
    /// `addr`, with `model`.
    #[cfg(test)]
    pub(crate) fn sign_kingston(&self, addr: u8, model: u8) {
        self.mark(addr, |s| {
            s.kingston = KINGSTON_ALL;
            s.kingston_model = Some(model);
            s.kingston_read = true;
        });
    }

    /// The stick at `addr` gets nothing more: a Corsair stick that can't be lit
    /// live or stopped answering, or a Kingston stick a write failed at five times
    /// (until the next search).
    pub(crate) fn shut(&self, addr: u8) {
        self.state().shut.insert(addr);
    }

    /// This search only tests again the sticks the last one found, at `addrs`.
    pub(crate) fn found_before(&self, addrs: impl IntoIterator<Item = u8>) {
        self.state().found_before.extend(addrs);
    }

    /// Tests: the ENE presence and signature reads (6.3 steps 1 and 2) as if the
    /// gate had seen them answered at `addr`.
    #[cfg(test)]
    pub(crate) fn sign(&self, addr: u8) {
        self.mark(addr, |s| {
            s.presence = true;
            s.ene = ENE_ALL;
        });
    }

    /// Tests: the Xtreem signature as if the gate had seen it answered at `addr`.
    #[cfg(test)]
    pub(crate) fn sign_xtreem(&self, addr: u8) {
        self.mark(addr, |s| s.xtreem = XTREEM_ALL);
    }

    /// The identity test passed at `addr`. Counted only where the gate saw the
    /// chip's own signature answered in this epoch (section 14, question 35).
    pub(crate) fn verify(&self, addr: u8, chip: Chip) {
        let now = self.now();
        let mut st = self.state();
        let seen = st.seen.get(&addr).filter(|s| s.epoch == now);
        let signed = match chip {
            Chip::EneDdr4 { .. } | Chip::EneDdr5 { .. } => seen.is_some_and(Seen::ene),
            Chip::Xtreem => seen.is_some_and(Seen::xtreem),
            Chip::CorsairDdr4 { .. } => seen.is_some_and(Seen::corsair),
            Chip::Kingston { ddr5, model } => {
                st.kingston_place(addr)
                    && (st.rules.board == Some(Memory::Ddr5)) == ddr5
                    && seen.is_some_and(|s| s.kingston(model))
            }
            Chip::Hyperx { blocks } => {
                addr == p::HYPERX
                    && blocks != 0
                    && blocks & !0x0F == 0
                    && st.hyperx_allowed(now)
                    && seen.is_some_and(Seen::hyperx)
            }
        };
        if signed {
            st.verified.insert(addr, (chip, Some(now)));
        } else {
            // An earlier pass doesn't count any more: the words read now are wrong.
            st.unverify(addr);
            tracing::warn!("0x{addr:02X}: no signature answered there in this epoch, so it doesn't count as identified");
        }
    }

    /// The stick at `addr` doesn't count as identified any more, and what the gate
    /// knew of its bracket is gone: its next take tests its identity again and
    /// starts afresh (12: another program took it over meanwhile).
    pub(crate) fn forget(&self, addr: u8) {
        self.state().unverify(addr);
    }

    /// 0x77 passed the full identity test with a known memory version (counted
    /// only after the gate saw its signature answered).
    pub(crate) fn ready_to_move(&self) {
        let now = self.now();
        let mut st = self.state();
        if st.signed_now(p::POWER_ON, now) {
            st.move_ready = Some(now);
        }
    }

    /// Whether `addr` passed its identity test in this epoch (since the last wake-up
    /// or abandoned mutex).
    pub(crate) fn verified(&self, addr: u8) -> bool {
        let now = self.now();
        self.state()
            .verified
            .get(&addr)
            .is_some_and(|(_, at)| *at == Some(now))
    }

    /// Checks every request of `ops` (one hold of the bus), as `scope` sends
    /// them. Nothing of a refused hold goes out.
    pub(crate) fn check(&self, scope: Scope, ops: &[Op]) -> Result<(), String> {
        let now = self.now();
        let mut st = self.state();
        let mut i = 0;
        let mut moved = false;
        while i < ops.len() {
            let op = &ops[i];
            let addr = op.addr();
            if addr >= p::FIRST_FORBIDDEN {
                return Err(refused(op, "nothing at 0x78 and above is ever touched"));
            }
            // Crucial's sticks and a board device sit at 0x20-0x23 (2.10).
            if p::CRUCIAL_MOVED.contains(&addr) {
                return Err(refused(op, "nothing at 0x20-0x23 is ever touched"));
            }
            if (addr == p::POWER_ON || addr == p::HYPERX || p::CRUCIAL_AFTER_MOVE.contains(&addr))
                && st.rules.left_out
            {
                return Err(refused(
                    op,
                    "nothing goes to 0x27, 0x39-0x3C or 0x77 on a board that names Crucial, Micron or Patriot or \
                     leaves a slot's maker empty",
                ));
            }
            // The SPDs and DDR5 hubs hold what the board needs to boot: whatever the
            // rest of this check allows, nothing is ever written there.
            if p::SPD.contains(&addr) && op.is_write() {
                return Err(refused(op, "nothing is ever written to an SPD or hub"));
            }
            // 0x77 on a DDR4 board: another maker's stick may wait there (section 11).
            if addr == p::POWER_ON && st.rules.board != Some(Memory::Ddr5) && !st.rules.power_on {
                return Err(refused(
                    op,
                    "nothing goes to 0x77 unless every filled slot holds an ENE maker's stick",
                ));
            }
            if let Scope::Stick(own) = scope
                && addr != own
            {
                return Err(refused(op, "not this stick's address"));
            }
            if st.abandoned
                && scope == Scope::Detect
                && st.known(addr).is_none()
                && !st.found_before.contains(&addr)
            {
                return Err(refused(
                    op,
                    "the SMBus mutex came from a program that ended holding it: until Candela \
                     restarts, only the sticks found before are tested (7.5)",
                ));
            }
            if st.corsair.contains(&addr) {
                i += st.check_corsair(&ops[i..], now)?;
                continue;
            }
            if st.kingston_place(addr) {
                st.check_kingston(scope, op, now)?;
                i += 1;
                continue;
            }
            if addr == p::HYPERX {
                st.check_hyperx(scope, op, now)?;
                i += 1;
                continue;
            }
            match op {
                Op::WriteWordData {
                    cmd: CMD_POINTER, ..
                } => {
                    let reg = p::pointed(op).unwrap_or_default();
                    if reg == p::MOVE_SLOT || reg == p::MOVE_ADDRESS {
                        if moved {
                            return Err(refused(
                                op,
                                "one move round per hold: 0x77 passes the presence and signature \
                                 reads again before each",
                            ));
                        }
                        st.check_move(scope, &ops[i..], now)?;
                        moved = true;
                        i += 4;
                        continue;
                    }
                    let Some(next) = ops.get(i + 1).filter(|n| n.addr() == addr) else {
                        return Err(refused(
                            op,
                            "a pointer write goes out only with its data, in one hold",
                        ));
                    };
                    st.check_pair(addr, reg, next, now)?;
                    i += 2;
                }
                Op::ReadByte { .. } => {
                    st.check_presence(op, now)?;
                    i += 1;
                }
                Op::ReadByteData { cmd, .. } if *cmd == CMD_READ => {
                    return Err(refused(
                        op,
                        "a read at the pointer goes out only right after its pointer write",
                    ));
                }
                Op::ReadByteData { cmd, .. } => {
                    st.check_read(op, *cmd, now)?;
                    i += 1;
                }
                Op::WriteByteData { .. } | Op::WriteBlockData { .. } => {
                    return Err(refused(
                        op,
                        "data goes out only right after its pointer write, in one hold",
                    ));
                }
                // Kingston's places took theirs above.
                Op::ReadWordData { .. } => {
                    return Err(refused(op, "not a Kingston identity read at a filled slot"));
                }
                _ => return Err(refused(op, "not a request this driver sends")),
            }
        }
        if moved {
            // Each round needs the presence and signature at 0x77 again.
            st.seen.remove(&p::POWER_ON);
        }
        Ok(())
    }
}

impl State {
    /// Takes back `addr`'s identity mark and its bracket (see [`Session::forget`]).
    fn unverify(&mut self, addr: u8) {
        if let Some((_, at)) = self.verified.get_mut(&addr) {
            *at = None;
        }
        self.brackets.remove(&addr);
    }

    /// What the gate saw at `addr` in epoch `now`, started afresh in a new one.
    fn seen_now(&mut self, addr: u8, now: u64) -> &mut Seen {
        let seen = self.seen.entry(addr).or_default();
        if seen.epoch != now {
            *seen = Seen { epoch: now, ..Seen::default() };
        }
        seen
    }

    /// One of the eight Kingston places of this board's memory, with Kingston on.
    fn kingston_place(&self, addr: u8) -> bool {
        let base = match self.rules.board {
            Some(Memory::Ddr4) => p::KINGSTON_DDR4_BASE,
            Some(Memory::Ddr5) => p::KINGSTON_DDR5_BASE,
            None => return false,
        };
        self.rules.kingston && (base..base + 8).contains(&addr)
    }

    /// 0x27's test may run in epoch `now`: [`Session::allow_hyperx`] opened it, or
    /// the chip was found there earlier in this session (its own test after a
    /// wake-up).
    fn hyperx_allowed(&self, now: u64) -> bool {
        self.hyperx_open == Some(now) || matches!(self.known(p::HYPERX), Some(Chip::Hyperx { .. }))
    }

    /// What goes to a Kingston place (4.2, 7.3, 7.5): the identity words at a
    /// filled slot, during the search or the stick's own test; after the identity
    /// passed in this epoch, from the stick's own port, its state reads and the
    /// writes of 7.3, the colours, effect and brightness inside an open bracket.
    fn check_kingston(&self, scope: Scope, op: &Op, now: u64) -> Result<(), String> {
        let addr = op.addr();
        let chip = match self.chip_now(addr, now) {
            Some(Chip::Kingston { ddr5, .. }) => Some(ddr5),
            _ => None,
        };
        let own = scope == Scope::Stick(addr);
        let bracket = self
            .brackets
            .get(&addr)
            .filter(|(_, at)| *at == now)
            .map(|(b, _)| *b);
        let end = matches!(op, Op::WriteByteData { cmd: p::KINGSTON_BRACKET, value: p::KINGSTON_END, .. });
        if self.shut.contains(&addr) {
            // A stick given up still gets the end, while identified in this epoch.
            if end && own && chip.is_some() {
                return Ok(());
            }
            return Err(refused(op, "a write failed five times here: nothing more until the next search"));
        }
        if bracket == Some(Bracket::EndOwed) && !end {
            return Err(refused(op, "an end got no reply here: the end goes again next, nothing else"));
        }
        let last_color = |ddr5: bool| p::KINGSTON_COLORS + 3 * p::kingston_leds(ddr5) as u8 - 1;
        match *op {
            Op::ReadWordData { cmd, .. } => {
                let identity = matches!(cmd, 0x01..=0x04) || cmd == p::KINGSTON_MODEL;
                let found = matches!(self.known(addr), Some(Chip::Kingston { .. }));
                let state = cmd == p::KINGSTON_EFFECT
                    || cmd == p::KINGSTON_BRIGHTNESS
                    || chip.is_some_and(|ddr5| (p::KINGSTON_COLORS..=last_color(ddr5)).contains(&cmd));
                let identity_read = identity && (self.kingston.contains(&addr) || found);
                let state_read = state && own && chip.is_some();
                if identity_read || state_read {
                    Ok(())
                } else {
                    Err(refused(op, "not a Kingston identity read at a filled slot, nor a state read of a stick identified here"))
                }
            }
            Op::WriteByteData { cmd, value, .. } => {
                let Some(ddr5) = chip else {
                    return Err(refused(op, "Kingston's identity words haven't been read here in this session"));
                };
                if !own {
                    return Err(refused(op, "nothing is written during the search"));
                }
                let open = bracket == Some(Bracket::Open);
                let colors = (p::KINGSTON_COLORS..=last_color(ddr5)).contains(&cmd);
                let ok = match cmd {
                    // No begin inside a bracket.
                    p::KINGSTON_BRACKET => value == p::KINGSTON_END || (value == p::KINGSTON_BEGIN && !open),
                    p::KINGSTON_EFFECT => {
                        open && (value == p::KINGSTON_LIVE
                            || (p::kingston_returnable(value) && self.starts.get(addr) == Some(value)))
                    }
                    p::KINGSTON_BRIGHTNESS => open && value <= p::MAX_BRIGHTNESS,
                    _ => open && colors,
                };
                if ok {
                    return Ok(());
                }
                let why = match cmd {
                    0x0B | 0x27 => "the sync registers 0x0B and 0x27 are never written".to_string(),
                    p::KINGSTON_BRACKET if value == p::KINGSTON_BEGIN => "a bracket is open here already".into(),
                    p::KINGSTON_BRACKET => format!("0x{value:02X} isn't a begin or an end"),
                    p::KINGSTON_EFFECT if !open || value == p::KINGSTON_LIVE => "not inside a begin and end".into(),
                    p::KINGSTON_EFFECT => format!("effect 0x{value:02X} is never written here"),
                    p::KINGSTON_BRIGHTNESS if open => format!("brightness goes up to {}", p::MAX_BRIGHTNESS),
                    _ if colors => "not inside a begin and end".into(),
                    _ => format!("register 0x{cmd:02X} is never written"),
                };
                Err(refused(op, &why))
            }
            _ => Err(refused(op, "not a request for a Kingston chip")),
        }
    }

    /// What goes to 0x27 (2.5.2, 7.4): nothing unless the rules allow the HyperX
    /// chip; its receive byte once [`Session::allow_hyperx`] opened the test (or the
    /// chip was found here before), 0xA0-0xAF after it answered; after the identity
    /// passed in this epoch, from its own port, the writes of 7.4 and G18.
    fn check_hyperx(&self, scope: Scope, op: &Op, now: u64) -> Result<(), String> {
        if !self.rules.hyperx || self.rules.board != Some(Memory::Ddr4) {
            return Err(refused(
                op,
                "nothing goes to 0x27 unless every filled slot names Kingston alone on a DDR4 board",
            ));
        }
        match *op {
            Op::ReadByte { .. } if self.hyperx_allowed(now) => Ok(()),
            Op::ReadByteData { cmd, .. }
                if p::ENE_SIGNATURE.contains(&cmd)
                    && self.hyperx_allowed(now)
                    && self.seen.get(&p::HYPERX).is_some_and(|s| s.epoch == now && s.presence) =>
            {
                Ok(())
            }
            Op::WriteByteData { cmd, value, .. } => {
                let Some(Chip::Hyperx { blocks }) = self.chip_now(p::HYPERX, now) else {
                    return Err(refused(op, "the HyperX chip's identity hasn't passed in this session"));
                };
                if scope != Scope::Stick(p::HYPERX) {
                    return Err(refused(op, "nothing is written during the search"));
                }
                // A colour (`false`) or brightness (`true`) register of a present
                // stick's block.
                let led = (0..4usize)
                    .filter(|&n| blocks & (1 << n) != 0)
                    .find_map(|n| p::hyperx_block_register(cmd.checked_sub(p::HYPERX_BLOCKS[n])?));
                let ok = match (cmd, led) {
                    (p::HYPERX_TRANSACTION, _) => matches!(value, 0x01..=0x03),
                    (_, Some(true)) => value <= p::MAX_BRIGHTNESS,
                    (_, Some(false)) => true,
                    _ => (cmd, value) == p::HYPERX_PER_LED || p::HYPERX_RAINBOW.contains(&(cmd, value)),
                };
                if ok {
                    Ok(())
                } else {
                    Err(refused(op, &format!("0x{value:02X} isn't written to register 0x{cmd:02X} of the HyperX chip")))
                }
            }
            _ => Err(refused(op, "not a request for the HyperX chip")),
        }
    }

    /// The gate saw the ENE presence and signature reads answered at `addr` in
    /// this epoch.
    fn signed_now(&self, addr: u8, now: u64) -> bool {
        self.seen
            .get(&addr)
            .is_some_and(|s| s.epoch == now && s.ene())
    }

    fn chip_now(&self, addr: u8, now: u64) -> Option<Chip> {
        self.verified
            .get(&addr)
            .filter(|(_, at)| *at == Some(now))
            .map(|(chip, _)| *chip)
    }

    /// Found at some time in this session: identity tests may run there again.
    fn known(&self, addr: u8) -> Option<Chip> {
        self.verified.get(&addr).map(|(chip, _)| *chip)
    }

    /// The move may run on this board at all (its switch, the makers, DDR4, no
    /// abandoned mutex); each round still needs 0x77's identity.
    fn move_allowed(&self) -> bool {
        self.rules.board == Some(Memory::Ddr4)
            && self.rules.ene_ddr4
            && self.rules.power_on
            && self.rules.ene_move
            && !self.abandoned
    }

    fn ene_ddr4_list(&self, addr: u8) -> bool {
        self.rules.ene_ddr4
            && self.rules.board == Some(Memory::Ddr4)
            && p::ene_ddr4_list().any(|a| a == addr)
    }

    fn xtreem_list(&self, addr: u8) -> bool {
        self.rules.xtreem
            && self.rules.board == Some(Memory::Ddr4)
            && p::XTREEM_LIST.contains(&addr)
    }

    /// What goes to a Corsair DDR4 stick (2.9.3, 2.9.4), at the start of `ops`: how
    /// many requests belong together.
    fn check_corsair(&self, ops: &[Op], now: u64) -> Result<usize, String> {
        let op = &ops[0];
        let addr = op.addr();
        if self.shut.contains(&addr) {
            return Err(refused(op, "this Corsair stick is left alone until Candela restarts"));
        }
        match op {
            Op::ReadByteData { cmd: corsair_dram::REG_ID_A | corsair_dram::REG_ID_B, .. } => Ok(1),
            Op::WriteByteData { .. } => {
                let block = corsair_dram::info_ops(addr);
                if !ops.starts_with(&block) {
                    Err(refused(op, "only the information block's two writes, with its reads, in one hold"))
                } else if !self
                    .seen
                    .get(&addr)
                    .is_some_and(|s| s.epoch == now && s.corsair())
                {
                    Err(refused(op, "Corsair's signature hasn't been read here"))
                } else {
                    Ok(block.len())
                }
            }
            Op::WriteBlockData { .. } => match self.chip_now(addr, now) {
                Some(Chip::CorsairDdr4 { line }) => p::corsair_frame_len(addr, line.leds, ops)
                    .ok_or_else(|| refused(op, "not one whole frame for this stick's LEDs")),
                _ => Err(refused(op, "no Corsair stick that takes live frames was identified here")),
            },
            _ => Err(refused(op, "not a request for a Corsair stick")),
        }
    }

    fn check_presence(&self, op: &Op, _now: u64) -> Result<(), String> {
        let addr = op.addr();
        let ok = self.ene_ddr4_list(addr)
            || self.ene_ddr5.contains(&addr)
            || matches!(self.known(addr), Some(Chip::EneDdr4 { .. } | Chip::EneDdr5 { .. }));
        if ok {
            Ok(())
        } else {
            Err(refused(
                op,
                "no identified maker's chip is looked for there",
            ))
        }
    }

    fn check_read(&self, op: &Op, cmd: u8, _now: u64) -> Result<(), String> {
        let addr = op.addr();
        if p::SPD.contains(&addr) {
            let ok = self.rules.slot_search
                && match self.rules.board {
                    Some(Memory::Ddr4) => cmd == 0x02,
                    Some(Memory::Ddr5) => matches!(cmd, 0x00 | 0x01 | 0x0B),
                    None => false,
                };
            return if ok {
                Ok(())
            } else {
                Err(refused(
                    op,
                    "only the slot search's reads go to an SPD or hub",
                ))
            };
        }
        let known = self.known(addr);
        let ene_known = matches!(known, Some(Chip::EneDdr4 { .. } | Chip::EneDdr5 { .. }));
        let ok = (cmd == 0x00 && (self.ene_ddr4_list(addr) || self.ene_ddr5.contains(&addr) || ene_known))
            || (p::ENE_SIGNATURE.contains(&cmd)
                && (self.ene_ddr4_list(addr) || self.ene_ddr5.contains(&addr) || ene_known))
            || (p::XTREEM_SIGNATURE.contains(&cmd)
                && (self.xtreem_list(addr) || known == Some(Chip::Xtreem)));
        if ok {
            Ok(())
        } else {
            Err(refused(
                op,
                "not an identity read for a chip looked for there",
            ))
        }
    }

    /// Identity registers behind the pointer may be read at an ENE place (the DDR4
    /// list, a DDR5 stick's address, a stick found before), and only where the
    /// presence and signature reads were answered in this epoch: on DDR5 too, no
    /// pointer write goes to a chip no read has identified (section 14, question
    /// 31). At 0x77 a pointer write reaches every stick still waiting there, so on
    /// a DDR4 board it goes out only on the way to the move (7.1.4 steps 2 and 3).
    fn identity_pointer(&self, addr: u8, now: u64) -> bool {
        let at_power_on = addr == p::POWER_ON && self.rules.board == Some(Memory::Ddr4);
        let place = self.ene_ddr4_list(addr)
            || self.ene_ddr5.contains(&addr)
            || matches!(self.known(addr), Some(Chip::EneDdr4 { .. } | Chip::EneDdr5 { .. }));
        place && self.signed_now(addr, now) && (!at_power_on || self.move_allowed())
    }

    fn check_pair(&self, addr: u8, reg: u16, next: &Op, now: u64) -> Result<(), String> {
        let identity = (p::VERSION..p::VERSION + 16).contains(&reg)
            || (p::MICRON..p::MICRON + 16).contains(&reg)
            || reg == p::LED_COUNT;
        let chip = self.chip_now(addr, now);
        match next {
            Op::ReadByteData { cmd: CMD_READ, .. } => {
                let state = matches!(chip, Some(Chip::EneDdr4 { .. } | Chip::EneDdr5 { .. }))
                    && (p::DIRECT_MODE..=p::DIRECTION).contains(&reg);
                let effect_colors = match chip {
                    Some(Chip::EneDdr5 { leds }) => (p::EFFECT_COLORS_GEN2
                        ..p::EFFECT_COLORS_GEN2 + 3 * leds as u16)
                        .contains(&reg),
                    _ => false,
                };
                if (identity && self.identity_pointer(addr, now)) || state || effect_colors {
                    Ok(())
                } else {
                    Err(refused(
                        next,
                        &format!("register 0x{reg:04X} isn't read here"),
                    ))
                }
            }
            Op::WriteByteData {
                cmd: CMD_WRITE,
                value,
                ..
            } => {
                let value = *value;
                if reg == p::APPLY_REG && value == p::SAVE {
                    return Err(refused(
                        next,
                        "0xAA at 0x80A0 saves to the stick (section 11)",
                    ));
                }
                let ok = match chip {
                    Some(Chip::EneDdr4 { generation, leds }) => {
                        let base = generation.direct_colors();
                        (reg == p::DIRECT_MODE && value <= 1)
                            || (reg == p::APPLY_REG && value == p::APPLY)
                            || (base..base + 3 * leds as u16).contains(&reg)
                    }
                    Some(Chip::EneDdr5 { leds }) => {
                        let base = p::EFFECT_COLORS_GEN2;
                        // The effect, speed and direction bytes take any value: the
                        // static effect (1), or the stick's own state read at start
                        // as the hand-back writes it back (section 14, question 21).
                        (reg == p::DIRECT_MODE && value == 0)
                            || (p::EFFECT..=p::DIRECTION).contains(&reg)
                            || (reg == p::APPLY_REG && value == p::APPLY)
                            || (base..base + 3 * leds as u16).contains(&reg)
                    }
                    Some(Chip::Xtreem) => {
                        (reg == p::XTREEM_DIRECT && value <= 1)
                            || (reg == p::XTREEM_APPLY && value == p::APPLY)
                    }
                    Some(Chip::CorsairDdr4 { .. } | Chip::Kingston { .. } | Chip::Hyperx { .. }) | None => false,
                };
                if ok {
                    Ok(())
                } else {
                    Err(refused(
                        next,
                        &format!("0x{value:02X} isn't written to register 0x{reg:04X} here"),
                    ))
                }
            }
            Op::WriteBlockData {
                cmd: CMD_WRITE_BLOCK,
                data,
                ..
            } => {
                let slot = |base: u16, leds: usize| {
                    data.len() == p::BLOCK
                        && reg >= base
                        && (reg - base).is_multiple_of(3)
                        && usize::from((reg - base) / 3) < leds
                };
                let ok = match chip {
                    Some(Chip::EneDdr4 { generation, leds }) => {
                        slot(generation.direct_colors(), leds)
                    }
                    Some(Chip::Xtreem) => slot(p::XTREEM_COLORS, p::XTREEM_LEDS),
                    _ => false,
                };
                if ok {
                    Ok(())
                } else {
                    Err(refused(
                        next,
                        &format!("no block write to register 0x{reg:04X} here"),
                    ))
                }
            }
            other => Err(refused(other, "not what follows a pointer write")),
        }
    }

    /// The four writes of one move round (13 G6), as one hold.
    fn check_move(&self, scope: Scope, ops: &[Op], now: u64) -> Result<(), String> {
        let first = &ops[0];
        let why = if scope != Scope::Detect {
            Some("only detection moves sticks")
        } else if first.addr() != p::POWER_ON {
            Some("sticks are only moved from 0x77")
        } else if self.rules.board != Some(Memory::Ddr4) {
            Some("sticks are never moved on a DDR5 board, nor where the memory type isn't known")
        } else if self.abandoned {
            Some(
                "the SMBus mutex came from a program that ended holding it: nothing is moved until Candela restarts",
            )
        } else if !self.move_allowed() {
            Some("the move isn't allowed on this board")
        } else if self.move_ready != Some(now) {
            Some("0x77 hasn't passed the full identity test with a memory version")
        } else if !self.signed_now(p::POWER_ON, now) {
            Some("0x77 hasn't passed the presence and signature reads in this round")
        } else {
            None
        };
        if let Some(why) = why {
            return Err(refused(first, why));
        }
        let shape = match ops.get(..4) {
            Some(
                [
                    Op::WriteWordData {
                        addr: a0,
                        cmd: CMD_POINTER,
                        value: v0,
                    },
                    Op::WriteByteData {
                        addr: a1,
                        cmd: CMD_WRITE,
                        value: slot,
                    },
                    Op::WriteWordData {
                        addr: a2,
                        cmd: CMD_POINTER,
                        value: v2,
                    },
                    Op::WriteByteData {
                        addr: a3,
                        cmd: CMD_WRITE,
                        value: target,
                    },
                ],
            ) if [*a0, *a1, *a2, *a3] == [p::POWER_ON; 4]
                && v0.swap_bytes() == p::MOVE_SLOT
                && v2.swap_bytes() == p::MOVE_ADDRESS =>
            {
                Some((*slot, *target))
            }
            _ => None,
        };
        let Some((slot, shifted)) = shape else {
            return Err(refused(first, "a move is exactly the four writes of 13 G6"));
        };
        let target = shifted >> 1;
        if slot > 7 {
            return Err(refused(&ops[1], "slot numbers go from 0 to 7"));
        }
        if shifted & 1 != 0 || !p::move_targets().any(|a| a == target) {
            return Err(refused(
                &ops[3],
                "the target must be in the list, and not 0x77, 0x4F, 0x66 or 0x67",
            ));
        }
        Ok(())
    }
}

/// The driver's way to the bus: a handle for some addresses, and the session's
/// gate in front of it.
#[derive(Clone)]
pub(crate) struct Port {
    bus: SharedBus,
    session: Arc<Session>,
    scope: Scope,
}

impl Port {
    /// Why the bus was lost, once it was ([`SharedBus::lost_because`]).
    pub(crate) fn lost_because(&self) -> Option<String> {
        self.bus.lost_because()
    }

    /// A port for `scope` on `bus`, whose handle only forwards to `addresses`.
    pub(crate) fn new(
        bus: &SharedBus,
        session: Arc<Session>,
        scope: Scope,
        addresses: &[u8],
    ) -> Self {
        Self {
            bus: bus.restricted(addresses),
            session,
            scope,
        }
    }

    pub(crate) fn session(&self) -> &Arc<Session> {
        &self.session
    }

    pub(crate) fn label(&self) -> &str {
        self.bus.label()
    }

    /// Sends `ops` as one hold of the bus, after the gate let every one of them
    /// through. The only place this driver reaches the bus. A hold with a write in
    /// it that takes the SMBus mutex abandoned sends nothing and fails; either way
    /// the session learns of it (7.5). A hold that never got the lock answers
    /// [`DeviceError::Timeout`], as the bus does ([`Port::hold`] tells it apart).
    pub(crate) fn send(&self, ops: Vec<Op>) -> DeviceResult<Vec<Reply>> {
        self.hold(ops).map_err(DeviceError::from)
    }

    /// [`Port::send`] that tells a hold the bus never sent, because another
    /// program kept the SMBus lock, from one that failed
    /// ([`HoldError::LockMissed`]).
    pub(crate) fn hold(&self, ops: Vec<Op>) -> Result<Vec<Reply>, HoldError> {
        if let Err(why) = self.session.check(self.scope, &ops) {
            tracing::warn!("{}: {why}", self.bus.label());
            return Err(HoldError::Failed(DeviceError::Protocol(why)));
        }
        let result = self.bus.hold_unless_abandoned(ops.clone());
        if !matches!(result, Err(HoldError::LockMissed | HoldError::NotRun(_))) {
            self.session.state().sent += 1;
        }
        // A hold that met an abandoned mutex teaches the gate nothing, and one
        // that never got the lock sent nothing.
        // A missed hold is observed for no family, on purpose: nothing went out.
        if !self.session.note_abandons(self.bus.abandoned_count())
            && !matches!(result, Err(HoldError::LockMissed))
        {
            self.session
                .observe(&ops, result.as_ref().ok().map(Vec::as_slice));
        }
        result
    }

    /// One request, its one reply.
    pub(crate) fn one(&self, op: Op) -> DeviceResult<Reply> {
        self.send(vec![op])?
            .pop()
            .ok_or_else(|| DeviceError::Protocol("no reply".into()))
    }

    /// One ENE register, read through the pointer in one hold.
    pub(crate) fn read_register(&self, addr: u8, reg: u16) -> DeviceResult<u8> {
        self.send(p::read_register(addr, reg))?
            .pop()
            .ok_or_else(|| DeviceError::Protocol("no reply".into()))?
            .into_byte()
    }

    /// `len` ENE registers from `reg` on, each read in a hold of its own.
    pub(crate) fn read_registers(&self, addr: u8, reg: u16, len: u16) -> DeviceResult<Vec<u8>> {
        (0..len)
            .map(|i| self.read_register(addr, reg + i))
            .collect()
    }
}

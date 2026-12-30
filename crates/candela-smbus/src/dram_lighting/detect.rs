//! The search (section 7.1): which family's chips may sit on this board (from
//! [`super::makers`]), the slot search, the identity tests, the ENE address move,
//! and the Kingston and HyperX identity reads. Every request goes through one
//! [`Port`]; what it may send is fixed in [`Rules`] before the first one.

use super::gate::{Chip, Memory, Port, Rules, Scope, Session};
use super::kingston::{self, Kit};
use super::makers::{Board, CorsairPlaces, Maker, Stick};
use super::protocol::{self as p, CorsairLine, Generation};
use super::sticks::LeftAlone;
use super::{BootMemo, DramSettings};
use crate::bus::SharedBus;
use crate::corsair_dram;
use candela_core::{DeviceError, DeviceResult};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Duration;

/// Wait between addresses in the scans, as OpenRGB does (6.3).
pub(crate) const PROBE_GAP: Duration = Duration::from_millis(1);
/// Most rounds of the move: one per slot (2.3.3).
const MOVE_ROUNDS: u8 = 8;

/// A stick found and identified.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FoundStick {
    pub addr: u8,
    pub chip: Chip,
    /// The ENE chip's version string, or a Corsair controller's firmware version;
    /// empty for Xtreem sticks.
    pub version: String,
    /// Its maker, where the sources tell it for this stick.
    pub maker: Option<Maker>,
    /// The product its part number names (Corsair).
    pub named: Option<&'static str>,
}

/// What a search is asked to do besides the board's facts.
pub(crate) struct Ask<'a> {
    pub settings: &'a DramSettings,
    pub board: &'a Board,
    /// The epoch counter of [`Session`]: identity marks count per epoch.
    pub epoch: Arc<AtomicU64>,
    /// Why the move can't run now, if it can't.
    pub move_blocked: Option<String>,
    /// Only test the identity again at the sticks an earlier search found (no
    /// switch turned on since, and no new search asked for).
    pub known: Option<Known<'a>>,
    /// The user started this search: asked for it (the website's rescan), or turned
    /// a family on since the service's last search (not at its first search, which
    /// is the start's). Only then does a note say that a part of the DDR5 search
    /// already ran since the PC last restarted, and only while the memory table names
    /// more sticks of that family than answered now: a start of the service says
    /// nothing of it (as little text as possible; with Windows' Fast Startup it would
    /// show after every start of the PC), nor does a search that lit every stick.
    pub asked: bool,
    /// What an earlier search in this boot did on a DDR5 board.
    pub ddr5: Option<&'a BootMemo>,
    /// Keeps the memo of this boot as a DDR5 search goes: each part as begun
    /// before its first request, and as it ended ([`Part`], 7.1).
    pub keep: &'a dyn Fn(&BootMemo),
    /// Corsair DDR4 sticks that get nothing more until Candela restarts.
    pub left_alone: &'a LeftAlone,
    /// What the Kingston sticks share: those given up until the next search, and
    /// the effects the gate saw them hold first.
    pub kit: &'a Kit,
    /// Wait between addresses (none in tests).
    pub gap: Duration,
}

/// What the last search found, for a search that only tests it again.
#[derive(Clone, Copy)]
pub(crate) struct Known<'a> {
    pub sticks: &'a [FoundStick],
    /// Its notes about Kingston sticks it named but doesn't light: repeated, not
    /// probed again.
    pub recognised: &'a [String],
}

/// What a search did and found.
#[derive(Default)]
pub(crate) struct Search {
    pub sticks: Vec<FoundStick>,
    /// Notes for the user: what was left alone and why, and `recognised`.
    pub notes: Vec<String>,
    /// The notes about Kingston sticks named but not lit.
    pub recognised: Vec<String>,
    /// The session the sticks' ports share (`None` when nothing was probed).
    pub session: Option<Arc<Session>>,
    /// On a DDR5 board: what to remember for the rest of the boot.
    pub ddr5: Option<BootMemo>,
}

/// The families that may be looked for on this board.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Families {
    pub ene_ddr5: bool,
    pub ene_ddr4: bool,
    /// Anything at 0x77 (DDR4): every filled slot holds an ENE maker's stick.
    pub power_on: bool,
    pub ene_move: bool,
    pub xtreem: bool,
    pub kingston: bool,
    pub hyperx: bool,
    pub corsair: bool,
    /// The board names Crucial, Micron or Patriot or leaves a slot's maker empty
    /// (section 14, question 46): nothing at 0x27 and 0x77, and the ENE DDR4 and
    /// Xtreem scans leave out 0x39-0x3C, where Crucial's sticks are moved to (2.10).
    pub left_out: bool,
}

impl Families {
    fn any(&self) -> bool {
        self.ene_ddr5 || self.ene_ddr4 || self.xtreem || self.kingston || self.hyperx || self.corsair
    }
}

/// What to look for, from the switches and what the sources name (7.1.1, 7.1.4
/// to 7.1.6): nothing for a maker they don't name.
///
/// After the third check (section 14): ENE DDR5 only for G.Skill, as no public
/// driver Candela follows lights KLEVV's sticks (question 37); nothing at 0x77
/// unless every filled slot holds an ENE maker's stick (32); the move only for one
/// kit, the same maker and part number in every slot (33); no Kingston reads on a
/// DDR4 board that also names Corsair (36). After wave 2: Kingston only where
/// [`Board::kingston_places`] allows it (questions 22 and 45); the HyperX chip
/// only on a DDR4 board where every filled slot names Kingston alone, whatever the
/// part numbers say (question 16); nothing at 0x27 or 0x77 on a board that names
/// Crucial, Micron or Patriot or leaves a slot's maker empty (question 46), and
/// nothing at 0x39-0x3C there either (2.10, section 11).
pub(crate) fn families(settings: &DramSettings, board: &Board, memory: Memory) -> Families {
    let ddr4 = memory == Memory::Ddr4;
    let ddr5 = memory == Memory::Ddr5;
    let corsair = settings.corsair_ddr4 && ddr4 && board.corsair_places().is_ok();
    // Never another maker's probes on a board whose sticks are all Corsair (2.9.2):
    // the ENE ones have made such sticks stop answering.
    if board.every_slot(|s| s.is(Maker::Corsair)) {
        return Families { corsair, ..Families::default() };
    }
    let left_out = board.left_out().is_some();
    let ene_ddr4 = settings.ene_ddr4
        && ddr4
        && [Maker::GSkill, Maker::TeamGroup, Maker::Geil]
            .iter()
            .any(|m| board.names(*m));
    let power_on = ene_ddr4 && !left_out && board.every_slot(Stick::ene_ddr4_for_move);
    let kingston = settings.kingston && board.kingston_places().is_ok();
    Families {
        ene_ddr5: settings.ene_ddr5 && ddr5 && board.names(Maker::GSkill),
        ene_ddr4,
        power_on,
        ene_move: power_on && settings.ene_ddr4_move && board.one_kit(),
        xtreem: settings.xtreem && ddr4 && board.names(Maker::TeamGroup),
        kingston,
        hyperx: kingston && ddr4 && !left_out && board.kingston_alone(),
        corsair,
        left_out,
    }
}

/// The addresses a search with `rules` (and these families) may reach: the
/// detection port's handle forwards nothing else.
pub(crate) fn addresses(memory: Memory, f: &Families, slot_search: bool) -> Vec<u8> {
    let mut out: BTreeSet<u8> = BTreeSet::new();
    if slot_search {
        out.extend(p::SPD);
    }
    let crucial = |a: &u8| f.left_out && p::CRUCIAL_AFTER_MOVE.contains(a);
    if f.ene_ddr4 {
        out.extend(
            p::ene_ddr4_list()
                .filter(|&a| a != p::POWER_ON || f.power_on)
                .filter(|a| !crucial(a)),
        );
    }
    if f.xtreem {
        out.extend(p::XTREEM_LIST.into_iter().filter(|a| !crucial(a)));
    }
    if f.ene_ddr5 {
        out.extend((0..8).map(|h| p::ENE_DDR5_BASE + h));
    }
    if f.kingston {
        let base = match memory {
            Memory::Ddr4 => p::KINGSTON_DDR4_BASE,
            Memory::Ddr5 => p::KINGSTON_DDR5_BASE,
        };
        out.extend((0..8).map(|n| base + n));
    }
    if f.hyperx {
        out.insert(p::HYPERX);
    }
    if f.corsair {
        out.extend((0..8).map(|n| p::CORSAIR_DDR4_BASE + n));
    }
    out.into_iter().collect()
}

/// Every address this driver may ever reach on a bus (for the bus's handle).
pub(crate) fn every_address() -> Vec<u8> {
    let mut all: BTreeSet<u8> = BTreeSet::new();
    all.extend(p::SPD);
    all.extend(p::ene_ddr4_list());
    all.extend(p::XTREEM_LIST);
    all.extend((0..8).map(|n| p::ENE_DDR5_BASE + n));
    all.extend((0..8).map(|n| p::KINGSTON_DDR4_BASE + n));
    all.extend((0..8).map(|n| p::KINGSTON_DDR5_BASE + n));
    all.insert(p::HYPERX);
    all.into_iter().collect()
}

/// Runs the search on `bus`.
pub(crate) fn search(bus: &SharedBus, ask: &Ask<'_>) -> Search {
    let mut out = Search::default();
    let Some(memory) = ask.board.memory() else {
        out.notes.push(if ask.board.table.is_empty() && ask.board.files.is_empty() {
            "Memory stick lighting: neither the firmware's memory table nor the kernel's SPD files could be \
             read, so the sticks' makers aren't known; nothing was probed."
                .into()
        } else {
            "Memory stick lighting: the memory table doesn't give one memory type (DDR4 or DDR5) for every \
             stick; nothing was probed."
                .into()
        });
        return out;
    };
    let mut f = families(ask.settings, ask.board, memory);
    // KLEVV DDR5: named from the memory table, never lit, and nothing goes to
    // them (section 14, question 37).
    if memory == Memory::Ddr5 && ask.board.names(Maker::Klevv) {
        out.notes.push(
            "Memory stick lighting: KLEVV DDR5 RGB sticks (recognised from the memory table). Lighting not \
             supported: no public driver for them is known to work, so Candela sends them nothing."
                .into(),
        );
    }
    let kingston_places = ask.board.kingston_places();
    if ask.settings.kingston
        && ask.board.names(Maker::Kingston)
        && let Err(why) = &kingston_places
    {
        out.notes.push(format!(
            "Memory stick lighting: Kingston sticks aren't looked for: {why}."
        ));
    }
    let corsair_places = ask.board.corsair_places();
    if ask.settings.corsair_ddr4
        && ask.board.names(Maker::Corsair)
        && let Err(why) = &corsair_places
    {
        out.notes.push(format!(
            "Memory stick lighting: Corsair DDR4 sticks aren't looked for: {why}."
        ));
        if !f.any() {
            return out;
        }
    }
    if !f.any() {
        out.notes.push(
            "Memory stick lighting: the memory table names no maker of a family that is turned on \
             (G.Skill, TeamGroup or GeIL for ENE DDR4, G.Skill for ENE DDR5, TeamGroup for \
             T-Force Xtreem, Kingston for Kingston FURY and HyperX, Corsair on DDR4 boards); nothing was \
             probed."
                .into(),
        );
        return out;
    }
    if f.ene_ddr4 && !f.power_on && ask.known.is_none() {
        out.notes.push(
            "Memory stick lighting: nothing was sent to 0x77, where ENE DDR4 sticks wait until they have \
             addresses of their own: the memory table lists sticks of other makers too (or doesn't name \
             every stick's maker), and another maker's stick there can lock up the memory bus. Sticks \
             still waiting there aren't found."
                .into(),
        );
    }
    if (f.ene_ddr4 || f.xtreem)
        && ask.known.is_none()
        && let Some(by) = ask.board.left_out_by()
    {
        out.notes.push(format!(
            "Memory stick lighting: 0x39-0x3C, where other programs move Crucial's sticks, aren't searched for \
             ENE DDR4 or T-Force Xtreem sticks ({by}); sticks another program moved there aren't found."
        ));
    }
    if f.ene_move {
        if ask.known.is_some() {
            // Only the sticks found before are tested again: nothing at 0x77.
            f.ene_move = false;
        } else if let Some(why) = &ask.move_blocked {
            out.notes.push(format!(
                "Memory stick lighting: ENE DDR4 sticks aren't moved now: {why}."
            ));
            f.ene_move = false;
        }
    }
    let ddr5 = memory == Memory::Ddr5;
    let memo = ask.ddr5.cloned().unwrap_or_default();
    let known_slots = ask.board.slots().or_else(|| memo.slots.clone());
    let slots_needed = ask.known.is_none()
        && (f.ene_ddr5 && !memo.ene_searched
            || f.kingston && !(ddr5 && memo.kingston_searched)
            || f.corsair);
    let slot_search = slots_needed && known_slots.is_none();
    let rules = Rules {
        board: Some(memory),
        slot_search,
        ene_ddr4: f.ene_ddr4,
        ene_move: f.ene_move,
        power_on: f.power_on,
        xtreem: f.xtreem,
        kingston: f.kingston,
        hyperx: f.hyperx,
        corsair: f.corsair,
        left_out: ask.board.left_out().is_some(),
    };
    let session = Session::new(rules, Arc::clone(&ask.epoch), bus.abandoned_count());
    session.share_starts(&ask.kit.starts);
    if let Some(known) = &ask.known {
        session.found_before(known.sticks.iter().map(|s| s.addr));
    }
    let port = Port::new(
        bus,
        Arc::clone(&session),
        Scope::Detect,
        &addresses(memory, &f, slot_search),
    );
    out.session = Some(Arc::clone(&session));

    if ddr5 {
        out.ddr5 = Some(memo.clone());
    }
    if ask.known.is_none() && memo.slots_unfinished && ask.board.slots().is_none() {
        out.notes.push(
            "Memory stick lighting: the search for filled memory slots began earlier and didn't finish. To \
             search again, restart the PC."
                .into(),
        );
    }
    let slots = match known_slots {
        Some(s) => {
            // From the kernel's files or this boot's memo: kept as they are now.
            if let Some(m) = out.ddr5.as_mut()
                && (slots_needed || memo.slots.is_some())
            {
                m.slots = Some(s.clone());
            }
            s
        }
        None if slot_search => {
            let part = Part::begin(&port, ask, &mut out, |m| {
                m.slots = Some(Vec::new());
                m.slots_unfinished = true;
            });
            let found = find_slots(&port, ask, memory, &mut out.notes);
            part.end(&port, ask, &mut out, |m, cut| {
                m.slots = Some(found.clone());
                m.slots_unfinished = cut;
            });
            found
        }
        None => Vec::new(),
    };

    // First, so no other maker's probe reaches a Corsair stick before its own
    // identity test.
    if f.corsair {
        let slots = match corsair_places {
            Ok(CorsairPlaces::Slots(named)) => named,
            _ => slots.clone(),
        };
        corsair_ddr4(&port, ask, &slots, &mut out);
    }
    if f.ene_ddr5 {
        ene_ddr5(&port, ask, &slots, &memo, &mut out);
    }
    if f.ene_ddr4 || f.xtreem {
        ddr4_scan(&port, ask, &f, &mut out);
    }
    // Kingston FURY, then the HyperX chip (7.1.5, 7.1.6): reads only, never a
    // write during the search.
    if f.kingston {
        let unread = kingston(&port, ask, memory, &slots, &kingston_places, &memo, &mut out);
        let lit = out.sticks.iter().any(|s| matches!(s.chip, Chip::Kingston { .. }));
        if f.hyperx {
            hyperx(&port, ask, &slots, &unread, &mut out);
        } else {
            if memory == Memory::Ddr4 && ask.known.is_none() && !lit {
                let why = ask
                    .board
                    .left_out()
                    .unwrap_or("not every filled slot names Kingston alone");
                out.notes.push(format!(
                    "Memory stick lighting: the HyperX chip at 0x27 isn't looked for: {why}."
                ));
            }
            if !unread.is_empty() {
                out.notes.push(unread_note(&unread, ""));
            }
        }
        out.notes.extend(out.recognised.iter().cloned());
    }
    if session.saw_abandoned() {
        out.notes.push(
            "Memory stick lighting: another program ended while holding the SMBus mutex; until Candela \
             starts again it only tests sticks it knows and moves none."
                .into(),
        );
    }
    out
}

/// On a DDR5 board, changes this boot's memo with `change` and keeps it at once
/// ([`Ask::keep`]): a part of the search as it begins, before its first request on
/// the bus, and as it ends ([`Part`]).
fn keep_memo(ask: &Ask<'_>, out: &mut Search, change: impl FnOnce(&mut BootMemo)) {
    if let Some(m) = out.ddr5.as_mut() {
        change(m);
        (ask.keep)(m);
    }
}

/// A part of a DDR5 search under way (the slot search, ENE, Kingston), which runs
/// once per boot (7.1): it counts as run from its first request that may have
/// reached the bus on.
struct Part {
    /// This boot's memo before the part was kept as begun.
    before: Option<BootMemo>,
    /// The session's count of holds that may have reached the bus then
    /// ([`Session::sent`]).
    sent: u64,
}

impl Part {
    /// Keeps the part as begun (`mark`) before its first request: a service that
    /// ends in that request (the emergency service ended it, a crash) leaves the
    /// mark, and the part isn't run again in this boot.
    fn begin(port: &Port, ask: &Ask<'_>, out: &mut Search, mark: impl FnOnce(&mut BootMemo)) -> Part {
        let part = Part {
            before: out.ddr5.clone(),
            sent: port.session().sent(),
        };
        keep_memo(ask, out, mark);
        part
    }

    /// Keeps the part as it ended. When a request of it may have reached the bus, it
    /// ran: `result` writes what it found, and is told whether a port met an
    /// abandoned SMBus mutex (the gate refuses what a search would still send after
    /// that, so the part was cut short and is kept as unfinished). When none did,
    /// the memo is put back as it was before the mark and kept so: the part hasn't
    /// run, and the next search runs it.
    fn end(self, port: &Port, ask: &Ask<'_>, out: &mut Search, result: impl FnOnce(&mut BootMemo, bool)) {
        if port.session().sent() > self.sent {
            let cut = port.session().saw_abandoned();
            keep_memo(ask, out, |m| result(m, cut));
        } else if let Some(before) = self.before {
            keep_memo(ask, out, |m| *m = before);
        }
    }
}

/// Whether a search must stop probing where it found nothing before: the SMBus
/// mutex came from a program that ended holding it (7.5). The gate refuses those
/// requests anyway; this keeps the search from asking.
fn halted(port: &Port, ask: &Ask<'_>) -> bool {
    ask.known.is_none() && port.session().saw_abandoned()
}

/// The filled slots (DDR4) or HIDs (DDR5), with reads only (7.1.1).
fn find_slots(port: &Port, ask: &Ask<'_>, memory: Memory, notes: &mut Vec<String>) -> Vec<u8> {
    let gap = ask.gap;
    let mut slots = Vec::new();
    for n in 0..8u8 {
        if halted(port, ask) {
            break;
        }
        let spd = 0x50 + n;
        match memory {
            Memory::Ddr4 => {
                if port.one(p::read_command(spd, 0x02)).is_ok() {
                    slots.push(n);
                }
            }
            Memory::Ddr5 => {
                let Ok(mr0) = port
                    .one(p::read_command(spd, 0x00))
                    .and_then(|r| r.into_byte())
                else {
                    sleep(gap);
                    continue;
                };
                slots.push(n);
                let mr1 = port
                    .one(p::read_command(spd, 0x01))
                    .and_then(|r| r.into_byte())
                    .ok();
                let mr11 = port
                    .one(p::read_command(spd, 0x0B))
                    .and_then(|r| r.into_byte())
                    .ok();
                let normal = mr0 == 0x51 && matches!(mr1, Some(0x08 | 0x18)) && mr11 == Some(0);
                if !normal {
                    notes.push(match mr11 {
                        Some(v) if v != 0 => format!(
                            "Memory stick lighting: the DDR5 hub at 0x{spd:02X} has its page register left at \
                             {}{} by another program; Candela leaves it so (a full shutdown resets it).",
                            v & 0x07,
                            if v & 0x08 != 0 { " with two-byte addressing" } else { "" }
                        ),
                        _ => format!(
                            "Memory stick lighting: the DDR5 hub at 0x{spd:02X} doesn't read like one \
                             (0x{mr0:02X}); its slot counts as filled, and Candela writes nothing to it."
                        ),
                    });
                }
            }
        }
        sleep(gap);
    }
    slots
}

fn sleep(gap: Duration) {
    if !gap.is_zero() {
        std::thread::sleep(gap);
    }
}

/// What the identity test of 6.3 said at one address.
pub(crate) enum Identity {
    /// Nothing answered.
    Absent,
    /// Something answered, but not an ENE chip's signature.
    NotEne,
    /// An ENE chip this driver leaves alone, and why.
    Refused(String),
    Ene {
        version: String,
        generation: Generation,
        leds: usize,
    },
}

/// The ENE signature (6.3 step 2): 0xA0 to 0xAF answer 0x00 to 0x0F.
fn ene_signature(port: &Port, addr: u8) -> bool {
    p::ENE_SIGNATURE.into_iter().all(|cmd| {
        port.one(p::read_command(addr, cmd))
            .and_then(|r| r.into_byte())
            .ok()
            == Some(p::ene_answer(cmd))
    })
}

/// The Xtreem signature (2.6): 0x90 to 0xA0 answer 0x10 to 0x20.
pub(crate) fn xtreem_signature(port: &Port, addr: u8) -> bool {
    p::XTREEM_SIGNATURE.into_iter().all(|cmd| {
        port.one(p::read_command(addr, cmd))
            .and_then(|r| r.into_byte())
            .ok()
            == Some(p::xtreem_answer(cmd))
    })
}

/// 6.3 steps 1 and 2: something answers (receive byte, or a read of command 0x00),
/// and the signature.
fn ene_presence_and_signature(port: &Port, addr: u8) -> Option<bool> {
    let answers =
        port.one(p::presence(addr)).is_ok() || port.one(p::read_command(addr, 0x00)).is_ok();
    answers.then(|| ene_signature(port, addr))
}

/// The full ENE DDR4 identity test (6.3, in order).
pub(crate) fn ene_ddr4_identity(port: &Port, addr: u8) -> Identity {
    match ene_presence_and_signature(port, addr) {
        None => return Identity::Absent,
        Some(false) => return Identity::NotEne,
        Some(true) => {}
    }
    // The gate took the answers in itself: the pointer reads may follow.
    let Ok(micron) = port.read_registers(addr, p::MICRON, 16) else {
        return Identity::Refused(format!("the ENE chip at 0x{addr:02X} stopped answering"));
    };
    if p::says_micron(&micron) {
        return Identity::Refused(format!(
            "the chip at 0x{addr:02X} says \"Micron\": a Crucial stick, which this driver doesn't cover"
        ));
    }
    let Ok(raw) = port.read_registers(addr, p::VERSION, 16) else {
        return Identity::Refused(format!("the ENE chip at 0x{addr:02X} stopped answering"));
    };
    let version = p::version_text(&raw);
    let Some(generation) = Generation::of(&version) else {
        return Identity::Refused(format!(
            "the ENE chip at 0x{addr:02X} reports version {version:?}, not a known memory version; left alone"
        ));
    };
    match port.read_register(addr, p::LED_COUNT) {
        Ok(n) if (1..=generation.max_leds()).contains(&usize::from(n)) => Identity::Ene {
            version,
            generation,
            leds: usize::from(n),
        },
        Ok(n) => Identity::Refused(format!(
            "the ENE chip at 0x{addr:02X} ({version}) reports {n} LEDs, more than its colour block holds; left alone"
        )),
        Err(_) => Identity::Refused(format!("the ENE chip at 0x{addr:02X} stopped answering")),
    }
}

/// The ENE DDR5 identity (7.1.4) in the order of 6.3, as OpenRGB runs it on DDR5
/// boards too (section 14, question 31): something answers and the signature
/// (reads only; where either fails, nothing is written), then through the pointer
/// the "Micron" check, the exact DDR5 version and the LED count. `Ok(None)`:
/// nothing answered.
pub(crate) fn ene_ddr5_identity(port: &Port, addr: u8) -> Result<Option<(String, usize)>, String> {
    match ene_presence_and_signature(port, addr) {
        None => return Ok(None),
        Some(false) => {
            return Err(format!(
                "the chip at 0x{addr:02X} answered, but not with the ENE signature (0xA0-0xAF reading \
                 0x00-0x0F); nothing was written to it"
            ));
        }
        Some(true) => {}
    }
    let gone = |e: DeviceError| format!("the ENE chip at 0x{addr:02X} stopped answering ({e})");
    let micron = port.read_registers(addr, p::MICRON, 16).map_err(gone)?;
    if p::says_micron(&micron) {
        return Err(format!(
            "the chip at 0x{addr:02X} says \"Micron\": a Crucial stick, which this driver doesn't cover"
        ));
    }
    let raw = port.read_registers(addr, p::VERSION, 16).map_err(gone)?;
    let version = p::version_text(&raw);
    if version != p::DDR5_VERSION {
        return Err(format!(
            "the chip at 0x{addr:02X} reports version {version:?}, not the DDR5 memory version {}; left alone",
            p::DDR5_VERSION
        ));
    }
    let leds = match port.read_register(addr, p::LED_COUNT) {
        Ok(n) if (1..=Generation::Second.max_leds()).contains(&usize::from(n)) => usize::from(n),
        Ok(n) => {
            return Err(format!(
                "the ENE chip at 0x{addr:02X} reports {n} LEDs; left alone"
            ));
        }
        Err(e) => return Err(gone(e)),
    };
    tracing::info!("ENE DDR5 stick at 0x{addr:02X}: {version}, {leds} LEDs");
    Ok(Some((version, leds)))
}

/// The maker of the DDR5 stick at HID `hid`: G.Skill, by the kernel's file for
/// it or because every stick in the memory table is G.Skill's.
fn ddr5_maker(board: &Board, hid: u8) -> Option<Maker> {
    if let Some(s) = board.files.iter().find(|s| s.spd == Some(0x50 + hid)) {
        return s.is(Maker::GSkill).then_some(Maker::GSkill);
    }
    board.every_slot(|s| s.is(Maker::GSkill)).then_some(Maker::GSkill)
}

/// ENE DDR5 sticks: G.Skill's only. KLEVV's are named from the memory table and
/// get nothing (section 14, question 37), so a board with both is a mixed kit.
fn ene_ddr5(port: &Port, ask: &Ask<'_>, slots: &[u8], memo: &BootMemo, out: &mut Search) {
    let all_ene = ask.board.every_slot(|s| s.is(Maker::GSkill));
    let named: Vec<u8> = ask.board.hids_of(Maker::GSkill);
    let fresh = ask.known.is_none() && !memo.ene_searched;
    // In a boot that already had its search, only the sticks it found.
    let earlier: Vec<u8> = if let Some(known) = &ask.known {
        known
            .sticks
            .iter()
            .filter(|s| matches!(s.chip, Chip::EneDdr5 { .. }))
            .map(|s| s.addr - p::ENE_DDR5_BASE)
            .collect()
    } else if memo.ene_searched {
        memo.ene.clone()
    } else {
        slots.to_vec()
    };
    // Each only where a search now may look (7.1.4): every filled slot G.Skill, or
    // the kernel's file names G.Skill for that HID; and where the kernel's files list
    // the filled slots, one of those. The memo or the last search may be older than
    // the sticks (a shutdown with Fast Startup or a hibernation in between).
    let listed = ask.board.slots();
    let hids: Vec<u8> = earlier
        .iter()
        .copied()
        .filter(|h| all_ene || named.contains(h))
        .filter(|h| listed.as_ref().is_none_or(|l| l.contains(h)))
        .collect();
    if !all_ene && named.is_empty() && (fresh || !earlier.is_empty()) {
        out.notes.push(
            "Memory stick lighting: not every stick in the memory table is G.Skill, so ENE DDR5 \
             sticks aren't looked for (a mixed kit is left alone)."
                .into(),
        );
    }
    let part = (fresh && !hids.is_empty()).then(|| {
        Part::begin(port, ask, out, |m| {
            m.ene_searched = true;
            m.ene = Vec::new();
            m.ene_unfinished = true;
        })
    });
    let mut found = Vec::new();
    for hid in hids {
        if halted(port, ask) {
            break;
        }
        let addr = p::ENE_DDR5_BASE + hid;
        if addr == p::POWER_ON
            && let Some(why) = ask.board.left_out()
        {
            // Section 14, question 46: the one place this rule costs a family that
            // lit before.
            out.notes.push(format!(
                "Memory stick lighting: the G.Skill stick at 0x77 (HID 7) isn't looked for: {why}."
            ));
            continue;
        }
        port.session().allow_ene_ddr5(hid);
        match ene_ddr5_identity(port, addr) {
            Ok(Some((version, leds))) => {
                let chip = Chip::EneDdr5 { leds };
                port.session().verify(addr, chip);
                found.push(hid);
                out.sticks.push(FoundStick {
                    addr,
                    chip,
                    version,
                    maker: ddr5_maker(ask.board, hid),
                    named: None,
                });
            }
            Ok(None) => tracing::debug!("nothing answered at 0x{addr:02X}"),
            Err(note) => out.notes.push(format!("Memory stick lighting: {note}.")),
        }
        sleep(ask.gap);
    }
    if ask.known.is_some() {
        // Only the sticks found before were tested again; the memo stays.
    } else if memo.ene_unfinished {
        out.notes.push(
            "Memory stick lighting: the search for ENE DDR5 sticks began earlier and didn't finish. To search \
             again, restart the PC."
                .into(),
        );
    } else if memo.ene_searched {
        // Only for a search the user started, and only while a stick is missing.
        if ask.asked && ask.board.count_of(Maker::GSkill) > found.len() {
            out.notes.push(
                "Memory stick lighting: the search for ENE DDR5 sticks already ran since the PC last restarted; \
                 Candela only tested the sticks it found then. To search again, restart the PC."
                    .into(),
            );
        }
    } else if let Some(part) = part {
        part.end(port, ask, out, |m, cut| {
            m.ene_searched = true;
            m.ene = found;
            m.ene_unfinished = cut;
        });
    }
}

/// What the identity test of 2.9.3 said at one address.
pub(crate) enum CorsairIdentity {
    /// Nothing answered, or not with Corsair's signature. Nothing was written.
    NotThere,
    /// The bus was busy, or the block's CRC never fitted: a later search may try
    /// again.
    Unread(DeviceError),
    /// A Corsair stick that gets nothing more until Candela restarts, and why.
    LeaveAlone(String),
    Live { line: &'static CorsairLine, firmware: String },
}

/// Corsair's signature (2.9.3 step 1). Reads only; the second register is read only
/// when the first fits.
pub(crate) fn corsair_signature(port: &Port, addr: u8) -> DeviceResult<bool> {
    let read = |cmd| port.one(p::read_command(addr, cmd)).and_then(|r| r.into_byte());
    Ok(corsair_dram::ID_A.contains(&read(corsair_dram::REG_ID_A)?)
        && corsair_dram::ID_B.contains(&read(corsair_dram::REG_ID_B)?))
}

/// The Corsair DDR4 identity (2.9.3): the signature, then the information block.
pub(crate) fn corsair_identity(port: &Port, addr: u8, gap: Duration) -> CorsairIdentity {
    match corsair_signature(port, addr) {
        Ok(true) => {}
        Err(DeviceError::Timeout) => return CorsairIdentity::Unread(DeviceError::Timeout),
        Ok(false) | Err(_) => return CorsairIdentity::NotThere,
    }
    // The gate took the signature's answers in itself: the block may follow.
    let mut last = DeviceError::Timeout;
    for attempt in 0..p::CORSAIR_INFO_TRIES {
        if attempt > 0 {
            sleep(gap);
        }
        let raw = match port.send(corsair_dram::info_ops(addr)) {
            Ok(replies) => corsair_dram::checked_info(replies),
            Err(e) => Err(e),
        };
        let raw = match raw {
            Ok(raw) => raw,
            // The bus was busy, or the CRC didn't fit (or the hold met an abandoned
            // mutex, after which the gate wants the signature again).
            Err(e @ (DeviceError::Timeout | DeviceError::Protocol(_))) => {
                last = e;
                continue;
            }
            Err(DeviceError::Disconnected) => return CorsairIdentity::Unread(DeviceError::Disconnected),
            Err(e) => {
                return CorsairIdentity::LeaveAlone(format!(
                    "the Corsair stick at 0x{addr:02X} stopped answering ({e})"
                ));
            }
        };
        let info = corsair_dram::parse_info(&raw);
        // Byte 8, byte 9, then a word (2.9.3).
        let firmware = format!("{}.{}.{}", raw[8], raw[9], u16::from_le_bytes([raw[10], raw[11]]));
        let line = p::corsair_line(info.pid).filter(|_| info.vid == p::CORSAIR_VENDOR);
        return match line {
            None => CorsairIdentity::LeaveAlone(format!(
                "the Corsair stick at 0x{addr:02X} has the unknown product id 0x{:04X} (firmware {firmware}, \
                 protocol {}), so Candela doesn't drive it",
                info.pid, info.protocol
            )),
            Some(line) if info.protocol < corsair_dram::MIN_DIRECT_PROTOCOL => {
                CorsairIdentity::LeaveAlone(format!(
                    "the stick at 0x{addr:02X} ({}, firmware {firmware}) can't be lit live: its protocol {} only \
                     has stored effects",
                    line.name, info.protocol
                ))
            }
            Some(line) => CorsairIdentity::Live { line, firmware },
        };
    }
    CorsairIdentity::Unread(last)
}

/// The product line the part number names for the stick in slot `n`: from the
/// kernel's file for the slot, or the one line every stick in the memory table
/// shares (2.9.1).
fn corsair_named(board: &Board, n: u8, line: &CorsairLine) -> Option<&'static str> {
    let (name, leds) = match board.files.iter().find(|s| s.spd == Some(0x50 + n)) {
        Some(file) => file.corsair_product()?,
        None => {
            let first = board.table.first()?.corsair_product()?;
            if !board.every_slot(|s| s.corsair_product() == Some(first)) {
                return None;
            }
            first
        }
    };
    if leds != line.leds {
        tracing::warn!(
            "the part number of the stick in slot {n} says {name} ({leds} LEDs), its controller {} ({} LEDs); \
             the controller's count is used",
            line.name,
            line.leds
        );
    }
    Some(name)
}

/// Corsair DDR4 sticks (7.1.7) in the filled `slots` known to be Corsair's.
fn corsair_ddr4(port: &Port, ask: &Ask<'_>, slots: &[u8], out: &mut Search) {
    for why in ask.left_alone.notes() {
        out.notes.push(format!("Memory stick lighting: {why}."));
    }
    let slots: Vec<u8> = match &ask.known {
        // Found by the last search, where a search now may look: where the kernel's
        // files tell the slots, only those they name for a lit Corsair stick.
        Some(known) => known
            .sticks
            .iter()
            .filter(|s| matches!(s.chip, Chip::CorsairDdr4 { .. }))
            .map(|s| s.addr - p::CORSAIR_DDR4_BASE)
            .filter(|n| match ask.board.corsair_places() {
                Ok(CorsairPlaces::Slots(named)) => named.contains(n),
                _ => true,
            })
            .collect(),
        None => slots.to_vec(),
    };
    for n in slots {
        let addr = p::CORSAIR_DDR4_BASE + n;
        if ask.left_alone.has(addr) {
            continue;
        }
        if halted(port, ask) {
            break;
        }
        port.session().allow_corsair(n);
        // 10 ms between addresses and tries (2.9.3).
        let gap = if ask.gap.is_zero() { ask.gap } else { corsair_dram::PROBE_GAP };
        match corsair_identity(port, addr, gap) {
            CorsairIdentity::Live { line, firmware } => {
                tracing::info!("{} at 0x{addr:02X}, firmware {firmware}", line.name);
                let chip = Chip::CorsairDdr4 { line };
                port.session().verify(addr, chip);
                out.sticks.push(FoundStick {
                    addr,
                    chip,
                    version: firmware,
                    maker: Some(Maker::Corsair),
                    named: corsair_named(ask.board, n, line),
                });
            }
            CorsairIdentity::LeaveAlone(why) => {
                port.session().shut(addr);
                out.notes.push(format!("Memory stick lighting: {why}."));
                ask.left_alone.add(addr, why);
            }
            CorsairIdentity::Unread(e) => out.notes.push(format!(
                "Memory stick lighting: the Corsair stick at 0x{addr:02X} couldn't be identified ({e}). \
                 Another program may be using the memory bus."
            )),
            CorsairIdentity::NotThere => {
                tracing::info!("no Corsair lighting controller at 0x{addr:02X}");
            }
        }
        sleep(gap);
    }
}

/// What answered at 0x77, the address every ENE DDR4 stick starts at.
enum PowerOn {
    /// The full identity test passed with a memory version: the move may follow.
    Identified(String),
    /// The ENE presence and signature reads passed. Nothing was written there: a
    /// pointer write at 0x77 reaches every stick still waiting, so the rest of the
    /// identity test runs only on the way to the move (section 14, question 19).
    Signed,
}

/// ENE DDR4 and Xtreem: the list scan, the move and the scan after it (7.1.4).
pub(crate) fn ddr4_scan(port: &Port, ask: &Ask<'_>, f: &Families, out: &mut Search) {
    let known: Option<Vec<(u8, Chip)>> = ask
        .known
        .map(|k| k.sticks.iter().map(|s| (s.addr, s.chip)).collect());
    // `identify_77`: the full identity test at 0x77 (7.1.4 step 2), only when the
    // move may follow in this search.
    let scan = |out: &mut Search, skip: &[u8], identify_77: bool| -> Option<PowerOn> {
        let mut at_77 = None;
        for addr in p::ENE_LIST {
            // A search that only tests the sticks found before runs each one's
            // own test.
            let known_chip = match &known {
                Some(k) => match k.iter().find(|(a, _)| *a == addr) {
                    Some((_, chip)) => Some(*chip),
                    None => continue,
                },
                None => None,
            };
            if skip.contains(&addr) || halted(port, ask) {
                continue;
            }
            // Where other programs move Crucial's sticks, on a board that names
            // them (or doesn't name every maker): never read (2.10, section 11).
            if f.left_out && p::CRUCIAL_AFTER_MOVE.contains(&addr) {
                continue;
            }
            let ene = f.ene_ddr4
                && p::ene_ddr4_list().any(|a| a == addr)
                && !matches!(known_chip, Some(Chip::Xtreem));
            let xtreem = f.xtreem
                && p::XTREEM_LIST.contains(&addr)
                && !matches!(known_chip, Some(Chip::EneDdr4 { .. }));
            if !ene && !xtreem {
                continue;
            }
            // Never reached: the gate and the port's handle refuse 0x77 then too.
            if addr == p::POWER_ON && !f.power_on {
                continue;
            }
            if ene && addr == p::POWER_ON {
                at_77 = if identify_77 {
                    match ene_ddr4_identity(port, addr) {
                        Identity::Ene { version, .. } => {
                            port.session().ready_to_move();
                            Some(PowerOn::Identified(version))
                        }
                        Identity::Refused(note) => {
                            out.notes.push(format!("Memory stick lighting: {note}."));
                            None
                        }
                        Identity::NotEne | Identity::Absent => None,
                    }
                } else {
                    ene_presence_and_signature(port, addr)
                        .filter(|signed| *signed)
                        .map(|_| PowerOn::Signed)
                };
                sleep(ask.gap);
                continue;
            }
            let id = if ene {
                ene_ddr4_identity(port, addr)
            } else {
                Identity::NotEne
            };
            match id {
                Identity::Ene {
                    version,
                    generation,
                    leds,
                } => {
                    let chip = Chip::EneDdr4 { generation, leds };
                    port.session().verify(addr, chip);
                    out.sticks.push(FoundStick {
                        addr,
                        chip,
                        maker: ddr4_maker(&version),
                        named: None,
                        version,
                    });
                }
                Identity::Refused(note) => {
                    out.notes.push(format!("Memory stick lighting: {note}."))
                }
                Identity::NotEne if xtreem => {
                    if xtreem_signature(port, addr) {
                        port.session().verify(addr, Chip::Xtreem);
                        out.sticks.push(FoundStick {
                            addr,
                            chip: Chip::Xtreem,
                            version: String::new(),
                            maker: Some(Maker::TeamGroup),
                            named: None,
                        });
                    }
                }
                Identity::NotEne | Identity::Absent => {}
            }
            sleep(ask.gap);
        }
        at_77
    };
    let mut at_77 = scan(out, &[], f.ene_move);
    let mut moved = false;
    if let Some(PowerOn::Identified(version)) = &at_77
        && f.ene_move
    {
        if port.session().saw_abandoned() {
            out.notes.push(
                "Memory stick lighting: ENE DDR4 sticks aren't moved: another program ended while holding the \
                 SMBus mutex."
                    .into(),
            );
        } else {
            tracing::info!("ENE DDR4 sticks ({version}) at 0x77: giving them their own addresses");
            let rounds = move_sticks(port, ask);
            tracing::info!("the move ran {rounds} round(s)");
            moved = true;
            // 7.1.4 step 4: the list again, for the sticks that moved.
            let found: Vec<u8> = out.sticks.iter().map(|s| s.addr).collect();
            at_77 = scan(out, &found, false);
        }
    }
    if let Some(left) = at_77 {
        let what = match left {
            PowerOn::Identified(version) => format!("ENE DDR4 sticks ({version}) are"),
            PowerOn::Signed => "ENE DDR4 sticks are".into(),
        };
        let why = if moved {
            "They didn't take an address of their own (or none was free), so Candela leaves them there.".into()
        } else if !ask.settings.ene_ddr4_move {
            "Candela drives them only once they have addresses of their own: turn on \"Give ENE DDR4 sticks \
             their own addresses\" (read its warning first)."
                .to_string()
        } else if !ask.board.one_kit() {
            "Candela doesn't move them: the memory table doesn't show one kit (the same maker and part number \
             in every slot), and a stick of another kind waiting at 0x77 would receive the same writes."
                .to_string()
        } else {
            "They are not moved in this search.".to_string()
        };
        out.notes.push(format!(
            "Memory stick lighting: {what} still at 0x77, the address they start at, where a write reaches \
             all of them at once. {why}"
        ));
    }
}

/// The product line a DDR4 version stands for (2.3.1).
fn ddr4_maker(version: &str) -> Option<Maker> {
    match version {
        "DIMM_LED-0102" => Some(Maker::GSkill),
        "DIMM_LED-0103" => Some(Maker::TeamGroup),
        "AUDA0-E6K5-0101" => Some(Maker::Geil),
        _ => None,
    }
}

/// The ENE address move (2.3.3, 13 G6): before each round 0x77 passes the
/// presence and signature reads again; the target is the first free list entry
/// from the last one taken on (re-probed, never taken twice). Returns the rounds
/// that wrote.
fn move_sticks(port: &Port, ask: &Ask<'_>) -> u8 {
    let gap = ask.gap;
    let targets: Vec<u8> = p::move_targets().collect();
    let mut taken: Option<usize> = None;
    let mut rounds = 0;
    for slot in 0..MOVE_ROUNDS {
        if halted(port, ask) {
            break;
        }
        if port.one(p::presence(p::POWER_ON)).is_err() {
            break; // Nobody left at 0x77.
        }
        if !ene_signature(port, p::POWER_ON) {
            tracing::warn!("0x77 no longer passes the ENE signature; the move stops");
            break;
        }
        let start = taken.unwrap_or(0);
        let mut chosen = None;
        for (i, &addr) in targets.iter().enumerate().skip(start) {
            let free = port.one(p::presence(addr)).is_err();
            sleep(gap);
            if free && Some(i) != taken {
                chosen = Some(i);
                break;
            }
        }
        let Some(i) = chosen else {
            tracing::warn!("no free address left for slot {slot}; the move stops");
            break;
        };
        let target = targets[i];
        let ops = [
            p::write_register(p::POWER_ON, p::MOVE_SLOT, slot),
            p::write_register(p::POWER_ON, p::MOVE_ADDRESS, target << 1),
        ]
        .concat();
        if let Err(e) = port.send(ops) {
            tracing::warn!("the move of slot {slot} to 0x{target:02X} failed: {e}; the move stops");
            break;
        }
        taken = Some(i);
        rounds += 1;
        sleep(gap);
    }
    rounds
}

/// Kingston FURY (7.1.5, section 14 question 42): the five identity words at
/// the places [`Board::kingston_places`] allows, each tried three times 15 ms
/// apart, and nothing written: no begin before them, on no path. F U R Y and a
/// model of 2.4's table make a stick Candela lights. A stick whose words can't be
/// read stays dark, and the log says its identity couldn't be read without a
/// write. A search that only tests the sticks again reads at those it found; on
/// DDR5 the search runs once per boot.
/// Returns the addresses whose words couldn't be read.
fn kingston(
    port: &Port,
    ask: &Ask<'_>,
    memory: Memory,
    slots: &[u8],
    places: &Result<(), String>,
    memo: &BootMemo,
    out: &mut Search,
) -> Vec<u8> {
    let board = ask.board;
    let ddr5 = memory == Memory::Ddr5;
    let base = if ddr5 {
        p::KINGSTON_DDR5_BASE
    } else {
        p::KINGSTON_DDR4_BASE
    };
    let again = ask.known.is_some() || (ddr5 && memo.kingston_searched);
    let candidates: Vec<u8> = if let Some(known) = &ask.known {
        out.recognised = known.recognised.to_vec();
        // Found by the last search, where a search now may look: where the kernel's
        // files list the filled slots, one of those (the board's checks hold, or
        // nothing of Kingston's is read).
        let listed = board.slots();
        known
            .sticks
            .iter()
            .filter(|s| matches!(s.chip, Chip::Kingston { .. }))
            .map(|s| s.addr - base)
            .filter(|n| listed.as_ref().is_none_or(|l| l.contains(n)))
            .collect()
    } else if ddr5 && memo.kingston_searched {
        if memo.kingston_unfinished {
            out.notes.push(
                "Memory stick lighting: the search for Kingston DDR5 sticks began earlier and didn't finish. To \
                 search again, restart the PC."
                    .into(),
            );
        }
        out.recognised = memo.kingston_notes.clone();
        // Found earlier in this boot, and only where the sources allow it now.
        memo.kingston
            .iter()
            .copied()
            .filter(|n| places.is_ok() && slots.contains(n))
            .collect()
    } else {
        match places {
            Ok(()) => slots.to_vec(),
            Err(_) => return Vec::new(),
        }
    };
    let part = (!again && !candidates.is_empty()).then(|| {
        Part::begin(port, ask, out, |m| {
            m.kingston_searched = true;
            m.kingston = Vec::new();
            m.kingston_notes = Vec::new();
            m.kingston_unfinished = true;
        })
    });
    // Whether the service's stop cut the reads short.
    let cut = std::cell::Cell::new(false);
    let late = || {
        let late = ask.kit.too_late();
        cut.set(cut.get() || late);
        late
    };
    let mut found = Vec::new();
    let mut unread = Vec::new();
    for n in candidates {
        let addr = base + n;
        if let Some(why) = ask.kit.given_up.why(addr) {
            out.notes.push(format!("Memory stick lighting: {why}."));
            continue;
        }
        if halted(port, ask) {
            break;
        }
        port.session().allow_kingston(n);
        // Kingston's DDR5 pair in the kernel's file names the line more closely
        // than the model byte (2.4).
        let file = board.files.iter().find(|s| s.spd == Some(0x50 + n));
        let pair = file
            .and_then(|s| s.kingston_pair)
            .filter(|_| ddr5);
        let line = pair.and_then(|(v, m)| p::kingston_spd_pair(v, m));
        match kingston::identity(port, addr, ask.kit, &late) {
            kingston::Identity::Fury(model) => match p::kingston_model(ddr5, model) {
                Ok(name) => {
                    let chip = Chip::Kingston { ddr5, model };
                    port.session().verify(addr, chip);
                    found.push(n);
                    let named = line
                        .filter(|_| pair.and_then(|(v, _)| p::kingston_spd_pair(v, model)).is_some())
                        .unwrap_or(name);
                    tracing::info!("{named} at 0x{addr:02X} (model 0x{model:02X})");
                    out.sticks.push(FoundStick {
                        addr,
                        chip,
                        version: String::new(),
                        maker: Some(Maker::Kingston),
                        named: Some(named),
                    });
                }
                Err(what) => out.recognised.push(format!(
                    "Memory stick lighting: {what} at 0x{addr:02X}; not supported, Candela sends it nothing."
                )),
            },
            kingston::Identity::NotFury => tracing::info!(
                "0x{addr:02X} answered, but not with Kingston's identity; Candela sends it nothing"
            ),
            kingston::Identity::Unread => {
                tracing::info!(
                    "the identity of the stick at 0x{addr:02X} couldn't be read without a write; it stays dark"
                );
                if let Some(line) = line {
                    out.recognised.push(format!(
                        "Memory stick lighting: {line} at 0x{addr:02X} (named by its SPD file): its identity \
                         couldn't be read without a write, so Candela sends it nothing."
                    ));
                }
                unread.push(addr);
            }
        }
        sleep(ask.gap);
    }
    if let Some(part) = part {
        let notes = out.recognised.clone();
        part.end(port, ask, out, |m, halted| {
            m.kingston_searched = true;
            m.kingston = found;
            m.kingston_notes = notes;
            m.kingston_unfinished = halted || cut.get();
        });
    } else if ask.known.is_none()
        && ddr5
        && memo.kingston_searched
        && !memo.kingston_unfinished
        && ask.asked
        && board.count_of(Maker::Kingston) > found.len()
    {
        // Only for a search the user started, and only while a stick is missing.
        out.notes.push(
            "Memory stick lighting: the search for Kingston DDR5 sticks already ran since the PC last restarted; \
             Candela only tested the sticks it found then. To search again, restart the PC."
                .into(),
        );
    }
    unread
}

/// The note for Kingston places whose identity words couldn't be read (decision
/// of question 42: they stay dark), with `more` after it.
fn unread_note(unread: &[u8], more: &str) -> String {
    let at: Vec<String> = unread.iter().map(|a| format!("0x{a:02X}")).collect();
    format!(
        "Memory stick lighting: Kingston's identity couldn't be read without a write at {}{more}; Candela \
         sends nothing there.",
        at.join(", ")
    )
}

/// What 0x27 answered to the HyperX test (2.5.2).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum HyperxMiss {
    /// Nothing answered the receive byte.
    Absent,
    /// Something answered, but not each of 0xA0-0xAF with its own number: the
    /// sixteen answers, for the log (section 14, question 47).
    Answers(String),
}

/// The HyperX test (2.5.2, G18): a receive byte at 0x27, then the reads of
/// 0xA0-0xAF, each of which must answer its own number. Reads only, none once
/// `late` says the time for them is over (at the service's stop).
pub(crate) fn hyperx_identity(port: &Port, late: &dyn Fn() -> bool) -> Result<(), HyperxMiss> {
    if late() || port.one(p::presence(p::HYPERX)).is_err() {
        return Err(HyperxMiss::Absent);
    }
    let answers: Vec<Option<u8>> = p::ENE_SIGNATURE
        .map(|cmd| {
            (!late())
                .then(|| port.one(p::read_command(p::HYPERX, cmd)).and_then(|r| r.into_byte()).ok())
                .flatten()
        })
        .collect();
    if p::ENE_SIGNATURE.zip(&answers).all(|(cmd, a)| *a == Some(cmd)) {
        return Ok(());
    }
    let text: Vec<String> = p::ENE_SIGNATURE
        .zip(&answers)
        .map(|(cmd, a)| match a {
            Some(b) => format!("{cmd:02X}: {b:02X}"),
            None => format!("{cmd:02X}: none"),
        })
        .collect();
    Err(HyperxMiss::Answers(text.join(", ")))
}

/// The HyperX chip (7.1.6, section 14 question 44): only on a DDR4 board where
/// every filled slot names Kingston alone (the families), no stick sits at SPD
/// 0x54-0x57, and Kingston's reads ran at every filled slot with none passing (the
/// gate checks both, [`Session::allow_hyperx`]); then the receive byte and the
/// sixteen reads. Anything else: nothing is written at 0x27.
fn hyperx(port: &Port, ask: &Ask<'_>, slots: &[u8], unread: &[u8], out: &mut Search) {
    if out.sticks.iter().any(|s| matches!(s.chip, Chip::Kingston { .. })) {
        return; // A kit doesn't carry both chips (2.5.2).
    }
    let blocks = match &ask.known {
        Some(known) => known.sticks.iter().find_map(|s| match s.chip {
            Chip::Hyperx { blocks } => Some(blocks),
            _ => None,
        }),
        None => Some(slots.iter().filter(|&&n| n < 4).fold(0u8, |b, &n| b | 1 << n)),
    };
    let Some(blocks) = blocks.filter(|&b| b != 0) else {
        if !unread.is_empty() {
            out.notes.push(unread_note(unread, ""));
        }
        return;
    };
    if halted(port, ask) {
        return;
    }
    // Also for a chip found before: the memory table and the kernel's files as
    // they are now.
    let eight = ask.board.table.len() > 4 || slots.iter().any(|&n| n >= 4);
    let allowed = if eight {
        Err("a stick sits at SPD 0x54-0x57, and the HyperX chip drives four slots only, so nothing is sent to \
             0x27"
            .to_string())
    } else {
        port.session().allow_hyperx(slots)
    };
    if let Err(why) = allowed {
        out.notes.push(format!(
            "Memory stick lighting: the HyperX chip at 0x27 isn't looked for: {why}."
        ));
        if !unread.is_empty() {
            out.notes.push(unread_note(unread, ""));
        }
        return;
    }
    match hyperx_identity(port, &|| false) {
        Ok(()) => {
            let chip = Chip::Hyperx { blocks };
            port.session().verify(p::HYPERX, chip);
            tracing::info!("the HyperX chip answered at 0x27 (blocks 0b{blocks:04b})");
            out.sticks.push(FoundStick {
                addr: p::HYPERX,
                chip,
                version: String::new(),
                maker: Some(Maker::Kingston),
                named: None,
            });
        }
        Err(HyperxMiss::Absent) => {
            tracing::info!("nothing answered at 0x27");
            if !unread.is_empty() {
                out.notes.push(unread_note(unread, ", and nothing answered at 0x27"));
            }
        }
        Err(HyperxMiss::Answers(answers)) => {
            tracing::warn!("0x27 answered 0xA0-0xAF with {answers}");
            out.notes.push(format!(
                "Memory stick lighting: the chip at 0x27 isn't the HyperX chip (0xA0-0xAF answered {answers}, \
                 not each its own number); nothing is written to it."
            ));
        }
    }
}

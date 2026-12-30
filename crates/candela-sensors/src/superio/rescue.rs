//! The crash recovery of 7.6 on Windows, as open question 45 has it: what a crash
//! left taken over is handed back from the records on disk, and nothing more. The
//! service runs it at its start ([`super::recover_at_start`], and through
//! [`super::board::Board`] at every open of the chips), `candelaw` once after the
//! service died, and so may a separate rescue program; the caller makes sure no
//! running Candela holds the hardware.
//!
//! Each record gets one mutex hold for its whole sequence:
//!
//! 1. The chip is proven to be the record's: opened at the record's port pair as
//!    7.1 step 2 does (the id read without a key first, a chip found open never
//!    keyed or locked, nothing locked at 0x4E but what open question 44 allows),
//!    but a set I/O lock is never cleared here; its id and base equal the
//!    record's; its identity check of section 5 (the vendor id) passes.
//! 2. ITE: bank 0 and the polarity test of open question 38 first.
//! 3. The header's mode (Nuvoton) or control byte (ITE) is read. Automatic
//!    already, in this hold and in a second one: the record goes, nothing is
//!    written (one wrong read must not drop it). Manual below the record's
//!    lowest: not Candela's (7.8), left alone, the record kept.
//! 4. Otherwise the hand-back of 7.5, each write read back (open question 42).
//!
//! A chip that doesn't match, a locked window, a failed polarity test or an
//! output Candela no longer drives: nothing is written, the record is kept, and
//! the user is told to restart the PC. A hand-back that fails is tried again
//! every second for 10 s, then the header is set to manual 255 (never on a chip
//! that fails the polarity test, nor on the Gigabyte chips of open question 41,
//! which take only their saved bytes), the record kept, and the user told that a
//! restart gives every header back to the board.
//!
//! The EC layout (7.3.3.1's rescue) has a branch of its own after step 1: the
//! customer id, the board's name and the map they give must all equal the
//! record's, and the channel's presence bit must read set. Bit clear: the record
//! goes, nothing is written. Bit set with a command below the record's lowest:
//! left alone (7.8). Otherwise the hand-back transaction, the bit read back. A
//! fan engine that doesn't answer (0xA01 bit 7 left set, no phase, no answer to
//! done) gets nothing more, not even manual 255 (open question 49): the record is
//! kept and the user told.

use super::board::Platform;
use super::chips::{self, BoardName, Drive, Layout};
use super::control;
use super::detect::{self, Found, Identity, Probe};
use super::device::{RETRY_EVERY, RETRY_FOR};
use super::gate::Writes;
use super::lpc::{HOLD_WAIT, Io, Lpc, LpcError, LpcResult};
use super::records::{Record, RecordFile, Saved};
use super::{Clock, regs};

/// What the recovery of one record did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Recovered {
    pub text: String,
    /// Only a restart of the PC gives this header back now: the user must hear
    /// of it.
    pub restart: bool,
}

/// What restarting the PC does, for the messages that need it.
pub(crate) const RESTART: &str =
    "restart the PC to give every header back to the board (its BIOS sets them all at every start)";

/// Open question 49: the EC board's fan engine doesn't answer (a request left
/// set, among others).
pub(crate) const EC_PENDING: &str = "its saved setting is kept. On 800-series MSI boards a sleep and wake gives the headers back; a restart of the PC probably does too";

const AUTOMATIC: &str = "automatic already; its saved setting is dropped";

/// What one hold found.
enum Step {
    /// Handed back: the record goes.
    Done(&'static str),
    /// Automatic already: the record goes once a second hold reads the same.
    Automatic,
    /// Left alone on purpose, the record kept; `true`: only a restart helps.
    Keep(String, bool),
    /// No chip with the record's id and base at this port pair.
    NotHere(String),
    /// An access failed: tried again.
    Retry(String),
    /// Manual 255 went out (7.5's failure path).
    FullSpeed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    HandBack,
    FullSpeed,
}

/// Recovers one record through the module instances of both port pairs (index =
/// slot).
pub(crate) fn recover_record(
    lpcs: &mut [Lpc],
    clock: &dyn Clock,
    board: &BoardName,
    rec: &Record,
    file: &RecordFile,
) -> Recovered {
    let what = format!("{} header {}", rec.chip, rec.header);
    let slots: Vec<u8> = match rec.slot {
        Some(s) if usize::from(s) < lpcs.len() => vec![s],
        Some(s) => {
            return Recovered {
                text: format!("{what}: its port pair {s} isn't known; its saved setting is kept"),
                restart: true,
            };
        }
        None => (0..lpcs.len() as u8).collect(),
    };
    let mut not_here = Vec::new();
    for slot in slots {
        let lpc = &mut lpcs[usize::from(slot)];
        let started = clock.now();
        let mut automatic = false;
        let last_error = loop {
            match once(lpc, clock, slot, board, rec, Act::HandBack) {
                Step::Done(done) => return finished(&what, done, rec, file),
                Step::Automatic if automatic => return finished(&what, AUTOMATIC, rec, file),
                Step::Automatic => automatic = true,
                Step::Keep(why, restart) => {
                    return Recovered {
                        text: format!("{what}: {why}"),
                        restart,
                    };
                }
                Step::NotHere(why) => {
                    not_here.push(why);
                    break None;
                }
                Step::Retry(e) if clock.now().duration_since(started) >= RETRY_FOR => {
                    break Some(e);
                }
                Step::Retry(_) | Step::FullSpeed => clock.sleep(RETRY_EVERY),
            }
        };
        let Some(error) = last_error else {
            continue;
        };
        // 7.5's failure path, as its own sequence.
        let mut full = once(lpc, clock, slot, board, rec, Act::FullSpeed);
        if matches!(full, Step::Automatic) {
            full = once(lpc, clock, slot, board, rec, Act::FullSpeed);
        }
        let full = match full {
            Step::FullSpeed => Ok(()),
            Step::Done(done) => return finished(&what, done, rec, file),
            Step::Automatic => return finished(&what, AUTOMATIC, rec, file),
            Step::Keep(why, _) | Step::NotHere(why) | Step::Retry(why) => Err(why),
        };
        return Recovered {
            text: format!(
                "{what}: {}; {RESTART}",
                super::device::failed_message(&error, full)
            ),
            restart: true,
        };
    }
    tracing::info!("motherboard fans: {what}: {}", not_here.join("; "));
    Recovered {
        text: format!(
            "{what}: no such chip at 0x{:04X} now; nothing was written, its saved setting is kept; {RESTART}",
            rec.base
        ),
        restart: true,
    }
}

fn finished(what: &str, done: &str, rec: &Record, file: &RecordFile) -> Recovered {
    let text = match file.remove(rec) {
        Ok(()) => format!("{what}: {done}"),
        Err(e) => format!("{what}: {done}; {e}"),
    };
    Recovered {
        text,
        restart: false,
    }
}

/// One hold: the proof, the polarity test, the state, and the hand-back (or full
/// speed).
fn once(
    lpc: &mut Lpc,
    clock: &dyn Clock,
    slot: u8,
    board: &BoardName,
    rec: &Record,
    act: Act,
) -> Step {
    let r = lpc.hold(clock, HOLD_WAIT, |io| sequence(io, slot, board, rec, act));
    match r {
        Ok(step) => step,
        Err(e) => Step::Retry(e.to_string()),
    }
}

fn sequence(io: &mut Io<'_>, slot: u8, board: &BoardName, rec: &Record, act: Act) -> LpcResult<Step> {
    // 1. The chip is the record's; a set lock is never cleared here.
    let found: Found = match detect::open_slot(io, slot, board, false)? {
        Probe::Chip(f) => *f,
        Probe::Unusable { name, why } if rec.slot == Some(slot) => {
            return Ok(Step::Keep(
                format!("{name} can't be used now ({why}); nothing was written; {RESTART}"),
                true,
            ));
        }
        Probe::Unusable { name, why } => {
            return Ok(Step::NotHere(format!("{name} at slot {slot}: {why}")));
        }
        Probe::Nothing | Probe::Bridge => {
            return Ok(Step::NotHere(format!("nothing usable at slot {slot}")));
        }
    };
    if found.id != rec.id || found.base != rec.base {
        let why = format!(
            "{} (id 0x{:04X}, base 0x{:04X}) at slot {slot}",
            found.chip.name, found.id, found.base
        );
        return Ok(if rec.slot == Some(slot) {
            Step::Keep(
                format!("the chip there now is {why}, not the one its setting was saved from; nothing was written; {RESTART}"),
                true,
            )
        } else {
            Step::NotHere(why)
        });
    }
    let restart = |why: String| Ok(Step::Keep(format!("{why}; nothing was written; {RESTART}"), true));
    let identity = match detect::check_identity(io, &found)? {
        Ok(identity) => identity,
        Err(why) => return restart(why),
    };
    if found.chip.layout == Layout::Ec {
        return ec_sequence(io, &found, &identity, board, rec, act);
    }
    let parts = found.chip.ite;
    if rec.header == 0 || rec.header > found.chip.outputs {
        return restart(format!("the chip has no header {}", rec.header));
    }
    // 2. ITE: bank 0 and the polarity test.
    let mut restore_only = false;
    if let (Layout::Ite, Some(p)) = (found.chip.layout, parts) {
        let (ok, v) = regs::ite_polarity(io, found.base, &p)?;
        if !ok {
            io.gate.set_writes(Writes::None);
            return restart(format!(
                "its outputs are set up active low (register 0x14 reads 0x{v:02X}), so a speed would be inverted"
            ));
        }
        if chips::gigabyte_unconfirmed(&found.chip, found.version, board) {
            io.gate.set_writes(Writes::RestoreOnly);
            restore_only = true;
        }
        if p.drive_mask >> (rec.header - 1) & 1 == 0 {
            return restart("Candela no longer writes this output of this chip".into());
        }
    }
    let saved_matches = matches!(
        (rec.saved, parts),
        (Saved::Nuvoton { .. }, None) | (Saved::Ite { .. }, Some(_))
    );
    if matches!(found.chip.drive, Drive::No(_)) || !saved_matches {
        return restart("Candela doesn't write this chip's headers".into());
    }
    // 3. The header's state.
    let (mode, duty) = match parts {
        Some(p) => control::ite_state(io, found.base, &p, rec.header)?,
        None => control::nuvoton_state(io, found.base, rec.header)?,
    };
    let manual = match found.chip.layout {
        Layout::Ite => mode & regs::ite::AUTOMATIC == 0,
        _ => mode & regs::nct::MODE_FIELD == 0,
    };
    if !manual {
        return Ok(Step::Automatic);
    }
    if duty < rec.lowest {
        return Ok(Step::Keep(
            "manual at a duty Candela doesn't write (another program's, 7.8); left alone, its saved setting kept".into(),
            false,
        ));
    }
    // 4. The hand-back (or full speed), read back.
    control::arm_from(io, rec.header, rec.saved, rec.lowest, mode, parts.as_ref());
    match act {
        Act::HandBack => {
            match parts {
                Some(p) => control::ite_hand_back(io, found.base, &p, rec.header, rec.saved)?,
                None => control::nuvoton_hand_back(io, found.base, rec.header, rec.saved)?,
            }
            io.gate.disarm(rec.header);
            Ok(Step::Done("handed back to the board"))
        }
        Act::FullSpeed if restore_only => Ok(Step::Retry(
            "full speed isn't written to this chip (only its saved setting is)".into(),
        )),
        Act::FullSpeed => {
            match parts {
                Some(p) => control::ite_full(io, found.base, &p, rec.header)?,
                None => control::nuvoton_full(io, found.base, rec.header)?,
            }
            Ok(Step::FullSpeed)
        }
    }
}

/// 7.3.3.1's rescue for one EC record, after step 1 proved the chip id and base.
fn ec_sequence(
    io: &mut Io<'_>,
    found: &Found,
    identity: &Identity,
    board: &BoardName,
    rec: &Record,
    act: Act,
) -> LpcResult<Step> {
    let restart = |why: &str| Ok(Step::Keep(format!("{why}; nothing was written; {RESTART}"), true));
    let Saved::Ec {
        map,
        channel,
        customer,
        ..
    } = rec.saved
    else {
        return restart("Candela doesn't write this chip's headers");
    };
    // The identity of 7.3.3.1, every value equal to the record's.
    let same = chips::ec_map(&found.chip, found.id, identity.customer, board) == Ok(map)
        && identity.customer == Some(customer)
        && rec.board.as_ref() == Some(board)
        && rec.header == channel + 1;
    if !same {
        return restart("the board or its fan engine isn't the one its setting was saved from");
    }
    io.gate.set_ec_map(Some(map));
    if !control::ec_present(io, found.base, map, channel)? {
        return restart("the header isn't present on the board now");
    }
    // The header's state.
    let (manual, command) = control::ec_state(io, found.base, channel)?;
    if !manual {
        return Ok(Step::Automatic);
    }
    if command < rec.lowest {
        return Ok(Step::Keep(
            "manual at a duty Candela doesn't write (another program's, 7.8); left alone, its saved setting kept".into(),
            false,
        ));
    }
    // The hand-back (or full speed), read back.
    control::ec_arm(io, rec.saved, rec.lowest)?;
    let r = match act {
        Act::HandBack => control::ec_hand_back(io, found.base, channel, rec.saved),
        Act::FullSpeed => control::ec_full(io, found.base, channel),
    };
    match r {
        Ok(()) if act == Act::HandBack => {
            io.gate.disarm(rec.header);
            Ok(Step::Done("handed back to the board"))
        }
        Ok(()) => Ok(Step::FullSpeed),
        // Open question 49: no retry, no manual 255.
        Err(e @ LpcError::Engine { what, .. }) if what.silent() => {
            Ok(Step::Keep(format!("{e}; {EC_PENDING}"), true))
        }
        Err(e) => Err(e),
    }
}

/// The recovery of every Windows record in `file` (Linux records are left for
/// the hwmon path). The second list holds the messages the user must see.
pub(crate) fn recover_all(
    lpcs: &mut [Lpc],
    clock: &dyn Clock,
    board: &BoardName,
    file: &RecordFile,
) -> Vec<Recovered> {
    recover_some(lpcs, clock, board, file, &|_| true)
}

/// [`recover_all`] for the records `which` takes.
pub(crate) fn recover_some(
    lpcs: &mut [Lpc],
    clock: &dyn Clock,
    board: &BoardName,
    file: &RecordFile,
    which: &dyn Fn(&Record) -> bool,
) -> Vec<Recovered> {
    let records = match file.load_checked() {
        Ok(r) => r,
        Err(e) => {
            return vec![Recovered {
                text: format!(
                    "the saved settings of the headers Candela had taken over: {e}; nothing was handed back; {RESTART}"
                ),
                restart: true,
            }];
        }
    };
    let mut out = Vec::new();
    for rec in records {
        if matches!(rec.saved, Saved::Sysfs { .. }) || !which(&rec) {
            continue;
        }
        let r = recover_record(lpcs, clock, board, &rec, file);
        tracing::warn!("motherboard fans after the last run: {}", r.text);
        out.push(r);
    }
    out
}

/// [`recover_all`] through fresh module instances of `platform` (both port pairs),
/// which close again when it returns.
pub(crate) fn recover_on(platform: &mut dyn Platform, file: &RecordFile) -> Vec<Recovered> {
    let mut lpcs = Vec::new();
    for slot in 0..2u8 {
        let opened = platform
            .module()
            .and_then(|module| Ok((module, platform.mutex()?)));
        match opened {
            Ok((module, mutex)) => lpcs.push(Lpc::new(module, mutex, slot)),
            Err(e) => {
                return vec![Recovered {
                    text: format!(
                        "the headers Candela had taken over can't be handed back now: {e}; {RESTART}"
                    ),
                    restart: true,
                }];
            }
        }
    }
    let clock = platform.clock();
    let board = platform.board();
    recover_all(&mut lpcs, &*clock, &board, file)
}

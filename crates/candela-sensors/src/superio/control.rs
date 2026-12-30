//! Taking over, updating and handing back one header on Windows (7.3 to 7.5),
//! each step in one mutex hold, spelled out as G5, G6, G9 and G10 have them.
//!
//! - The saved bytes go to disk in the middle of the take-over hold, between the
//!   reads and the first write (G5); only then is the header armed in the gate.
//! - The read-back each sequence carries is the one its golden packet shows: G5
//!   reads the duty now of the header, G9 the control byte. The rest of what 7.3
//!   asks (the mode field still 0, the duty holding) is checked in the reading
//!   rounds of the next 2 s, which read every header's mode anyway (7.2; open
//!   question 14).
//! - ITE: every step starts with the bank check of 3.3 on banked chips, which G9
//!   and G10 leave out (open question 27): a write in the wrong bank would reach
//!   another register.
//! - Every mode, control, duty and 0x13 write is followed inside the same hold by
//!   its register selected again (bank and index) and read back; another value
//!   fails the step with [`LpcError::ReadBack`] (open question 42). G5, G6, G9 and
//!   G10 don't show these reads.
//! - Register 0x13 (4.4) follows the chip's [`MainBits`]: set when clear and put
//!   back on the chips LHM's way holds for; never written on the chips the
//!   out-of-tree it87 leaves it alone on, where an output whose bit reads clear
//!   isn't taken over (the lead's decision on open question 40); never touched on
//!   the IT8613E (open question 39).
//! - The EC layout (7.3.3.1): every change is one configuration transaction for
//!   one channel, inside one hold, as W2 to W7 spell it out: the take-over reads
//!   the customer id, the channel's presence bit, its manual bit and command, saves
//!   them, then sends the transaction; a change is judged by the transaction being
//!   accepted and the manual bit and command reading back (open question 48), and
//!   a hand-back by the bit alone (W5). A phase found open at step 1 is watched for
//!   1 s first (open question 50). A request is only ever sent by a transaction
//!   of this hold; nothing withdraws one (open question 49).

use super::chips::{EcMap, ITE_DUTY, IteParts, MainBits};
use super::gate::{Armed, ITE_MAIN};
use super::lpc::{Engine, Io, LpcError, LpcResult};
use super::records::Saved;
use super::regs::{self, ec, nct};

/// Decides what to save from what the take-over read (and whether the header was
/// in manual mode already), puts it on disk and returns the bytes to restore.
pub(crate) type Decide<'a> = &'a mut dyn FnMut(Saved, bool) -> Result<Saved, String>;

/// What a take-over saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Taken {
    /// The bytes a hand-back restores.
    pub saved: Saved,
    /// Nuvoton: the duty now of the header, read right after (G5 step 16).
    pub now: Option<u8>,
    /// ITE: the control byte read back shows manual mode (G9 step 12).
    pub manual: Option<bool>,
}

/// The bit of 0x13 output `header` has on chips whose 0x13 Candela sets.
fn main_bit(parts: &IteParts, header: u8) -> Option<u8> {
    (parts.main == MainBits::Set && header <= 3).then(|| header - 1)
}

fn wrong_saved() -> LpcError {
    LpcError::Wrong("saved bytes of another chip family".into())
}

fn nct_regs(header: u8) -> (u8, u8, u8) {
    let i = usize::from(header - 1);
    (
        (nct::MODE[i] >> 8) as u8,
        nct::MODE[i] as u8,
        nct::DUTY[i] as u8,
    )
}

/// 7.3.1, G5.
pub(crate) fn nuvoton_take_over(
    io: &mut Io<'_>,
    base: u16,
    header: u8,
    duty: u8,
    lowest: u8,
    decide: Decide<'_>,
) -> LpcResult<Taken> {
    let i = usize::from(header - 1);
    let (bank, mode_reg, duty_reg) = nct_regs(header);
    regs::nct_bank(io, base, bank)?;
    let mode = regs::nct_get(io, base, mode_reg)?;
    let old = regs::nct_get(io, base, duty_reg)?;
    let manual_now = mode & nct::MODE_FIELD == 0;
    let saved =
        decide(Saved::Nuvoton { mode, duty: old }, manual_now).map_err(LpcError::NotSaved)?;
    let Saved::Nuvoton {
        mode: saved_mode,
        duty: saved_duty,
    } = saved
    else {
        return Err(wrong_saved());
    };
    let manual = mode & 0x0F;
    io.gate.arm(Armed::Nuvoton {
        header,
        mode: nct::MODE[i],
        duty: nct::DUTY[i],
        manual,
        saved_mode,
        saved_duty,
        lowest,
    });
    regs::nct_bank(io, base, bank)?;
    // From the first write on, an error leaves a header that may have changed.
    let now = (|| {
        regs::nct_put_checked(io, base, bank, mode_reg, manual)?;
        regs::nct_put_checked(io, base, bank, duty_reg, duty)?;
        regs::nct_read(io, base, nct::DUTY_NOW[i])
    })()
    .map_err(after_write)?;
    Ok(Taken {
        saved,
        now: Some(now),
        manual: None,
    })
}

/// 7.4: a new duty.
pub(crate) fn nuvoton_set(io: &mut Io<'_>, base: u16, header: u8, duty: u8) -> LpcResult<()> {
    let (bank, _, duty_reg) = nct_regs(header);
    regs::nct_bank(io, base, bank)?;
    // From the duty's write on, an error leaves a header that may have changed.
    regs::nct_put_checked(io, base, bank, duty_reg, duty).map_err(after_write)
}

/// 7.5, G6: the saved duty, then the saved mode, each read back (G6 reads the
/// mode back; open question 42 the duty too). A value that doesn't read back fails
/// with [`LpcError::ReadBack`].
pub(crate) fn nuvoton_hand_back(
    io: &mut Io<'_>,
    base: u16,
    header: u8,
    saved: Saved,
) -> LpcResult<()> {
    let Saved::Nuvoton { mode, duty } = saved else {
        return Err(wrong_saved());
    };
    let (bank, mode_reg, duty_reg) = nct_regs(header);
    regs::nct_bank(io, base, bank)?;
    regs::nct_put_checked(io, base, bank, duty_reg, duty)?;
    regs::nct_put_checked(io, base, bank, mode_reg, mode)
}

/// 7.5's failure path: manual mode at 255.
pub(crate) fn nuvoton_full(io: &mut Io<'_>, base: u16, header: u8) -> LpcResult<()> {
    let Some(Armed::Nuvoton { manual, .. }) = io.gate.armed(header) else {
        return Err(LpcError::Refused("the header isn't armed".into()));
    };
    let (bank, mode_reg, duty_reg) = nct_regs(header);
    regs::nct_bank(io, base, bank)?;
    regs::nct_put_checked(io, base, bank, mode_reg, manual)?;
    regs::nct_put_checked(io, base, bank, duty_reg, 0xFF)
}

/// What a header shows now, for the crash recovery of 7.6: Nuvoton the mode byte
/// and the manual duty; ITE the control byte and the duty byte.
pub(crate) fn nuvoton_state(io: &mut Io<'_>, base: u16, header: u8) -> LpcResult<(u8, u8)> {
    let (bank, mode_reg, duty_reg) = nct_regs(header);
    regs::nct_bank(io, base, bank)?;
    Ok((
        regs::nct_get(io, base, mode_reg)?,
        regs::nct_get(io, base, duty_reg)?,
    ))
}

/// Arms a header from a record, for a hand-back of 7.6 (the take-over that armed
/// it was in an earlier run).
pub(crate) fn arm_from(
    io: &mut Io<'_>,
    header: u8,
    saved: Saved,
    lowest: u8,
    current: u8,
    parts: Option<&IteParts>,
) {
    let i = usize::from(header - 1);
    match (saved, parts) {
        (Saved::Nuvoton { mode, duty }, None) => io.gate.arm(Armed::Nuvoton {
            header,
            mode: nct::MODE[i],
            duty: nct::DUTY[i],
            manual: current & 0x0F,
            saved_mode: mode,
            saved_duty: duty,
            lowest,
        }),
        (Saved::Ite { control, duty, .. }, Some(parts)) => io.gate.arm(Armed::Ite {
            header,
            control: parts.control[i],
            duty: ITE_DUTY[i],
            manual: control & 0x7F,
            saved_control: control,
            saved_duty: duty,
            lowest,
            main_bit: main_bit(parts, header),
        }),
        _ => {}
    }
}

/// 7.3.2, G9 (after the bank check).
pub(crate) fn ite_take_over(
    io: &mut Io<'_>,
    base: u16,
    parts: &IteParts,
    header: u8,
    duty: u8,
    lowest: u8,
    decide: Decide<'_>,
) -> LpcResult<Taken> {
    let i = usize::from(header - 1);
    if parts.drive_mask >> i & 1 == 0 {
        return Err(LpcError::NotDriven(format!(
            "Candela doesn't drive output {header} of this chip (the sources disagree about it)"
        )));
    }
    let (control_reg, duty_reg) = (parts.control[i], ITE_DUTY[i]);
    let bit = header - 1;
    regs::ite_bank0(io, base, parts)?;
    let control = regs::ite_read(io, base, control_reg, parts)?;
    let old = regs::ite_read(io, base, duty_reg, parts)?;
    let main = if header <= 3 && parts.main != MainBits::Absent {
        Some(regs::ite_read(io, base, ITE_MAIN, parts)?)
    } else {
        None
    };
    if parts.main == MainBits::Never
        && let Some(m) = main
        && m >> bit & 1 == 0
    {
        return Err(LpcError::NotDriven(not_following(header)));
    }
    let read = Saved::Ite {
        control,
        duty: old,
        main_bit: main.map(|m| m >> bit & 1 != 0),
    };
    let saved = decide(read, control & 0x80 == 0).map_err(LpcError::NotSaved)?;
    let Saved::Ite {
        control: saved_control,
        duty: saved_duty,
        ..
    } = saved
    else {
        return Err(wrong_saved());
    };
    let manual = saved_control & 0x7F;
    io.gate.arm(Armed::Ite {
        header,
        control: control_reg,
        duty: duty_reg,
        manual,
        saved_control,
        saved_duty,
        lowest,
        main_bit: main_bit(parts, header),
    });
    // From the first write on, an error leaves a header that may have changed.
    let check = (|| {
        if parts.main == MainBits::Set
            && let Some(m) = main
            && m >> bit & 1 == 0
        {
            regs::ite_write_checked(io, base, ITE_MAIN, m | 1 << bit, parts)?;
        }
        regs::ite_write_checked(io, base, control_reg, manual, parts)?;
        regs::ite_write_checked(io, base, duty_reg, duty, parts)?;
        regs::ite_read(io, base, control_reg, parts)
    })()
    .map_err(after_write)?;
    Ok(Taken {
        saved,
        now: None,
        manual: Some(check & 0x80 == 0),
    })
}

/// 7.4: a new duty (after the bank check).
pub(crate) fn ite_set(
    io: &mut Io<'_>,
    base: u16,
    parts: &IteParts,
    header: u8,
    duty: u8,
) -> LpcResult<()> {
    regs::ite_bank0(io, base, parts)?;
    // From the duty's write on, an error leaves a header that may have changed.
    regs::ite_write_checked(io, base, ITE_DUTY[usize::from(header - 1)], duty, parts)
        .map_err(after_write)
}

/// 7.5, G10 (after the bank check): the saved duty, the saved control byte, the
/// 0x13 bit back if it differs (only where Candela sets it), each read back.
pub(crate) fn ite_hand_back(
    io: &mut Io<'_>,
    base: u16,
    parts: &IteParts,
    header: u8,
    saved: Saved,
) -> LpcResult<()> {
    let Saved::Ite {
        control,
        duty,
        main_bit: saved_bit,
    } = saved
    else {
        return Err(wrong_saved());
    };
    let i = usize::from(header - 1);
    let (control_reg, duty_reg) = (parts.control[i], ITE_DUTY[i]);
    regs::ite_bank0(io, base, parts)?;
    regs::ite_write_checked(io, base, duty_reg, duty, parts)?;
    regs::ite_write_checked(io, base, control_reg, control, parts)?;
    if let Some(bit) = main_bit(parts, header)
        && let Some(want) = saved_bit
    {
        let m = regs::ite_read(io, base, ITE_MAIN, parts)?;
        if (m >> bit & 1 != 0) != want {
            regs::ite_write_checked(io, base, ITE_MAIN, m ^ 1 << bit, parts)?;
        }
    }
    Ok(())
}

/// 7.5's failure path: manual mode at 255 (outputs 1 to 3 following their control
/// register where Candela sets 0x13).
pub(crate) fn ite_full(io: &mut Io<'_>, base: u16, parts: &IteParts, header: u8) -> LpcResult<()> {
    let Some(Armed::Ite { manual, .. }) = io.gate.armed(header) else {
        return Err(LpcError::Refused("the header isn't armed".into()));
    };
    let i = usize::from(header - 1);
    regs::ite_bank0(io, base, parts)?;
    if let Some(bit) = main_bit(parts, header) {
        let m = regs::ite_read(io, base, ITE_MAIN, parts)?;
        if m >> bit & 1 == 0 {
            regs::ite_write_checked(io, base, ITE_MAIN, m | 1 << bit, parts)?;
        }
    }
    regs::ite_write_checked(io, base, parts.control[i], manual, parts)?;
    regs::ite_write_checked(io, base, ITE_DUTY[i], 0xFF, parts)
}

/// Why an output whose bit of 0x13 reads clear isn't driven (open question 40).
pub(crate) fn not_following(header: u8) -> String {
    format!(
        "output {header} isn't set to follow its control register (register 0x13), and Candela doesn't change that on this chip"
    )
}

/// The control byte and the duty byte of an ITE output (7.6).
pub(crate) fn ite_state(
    io: &mut Io<'_>,
    base: u16,
    parts: &IteParts,
    header: u8,
) -> LpcResult<(u8, u8)> {
    let i = usize::from(header - 1);
    regs::ite_bank0(io, base, parts)?;
    Ok((
        regs::ite_read(io, base, parts.control[i], parts)?,
        regs::ite_read(io, base, ITE_DUTY[i], parts)?,
    ))
}

// ---- EC layout (7.3.3.1) ----

/// The writes of one transaction's step 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EcStep {
    /// Take over (or full speed): the command, then the manual bit set.
    TakeOver(u8),
    /// A new duty: the command, then the manual-mode register as read, its bit
    /// set; if the bit reads clear, the board took the header back and the
    /// register isn't written.
    Duty(u8),
    /// Hand back: the saved command, then the saved bit.
    HandBack { manual: bool, command: u8 },
}

fn engine(what: Engine, written: bool) -> LpcError {
    LpcError::Engine { what, written }
}

/// Reads 0xCF8 every 1 ms until `want` holds, for at most 1 s; the value that
/// held, or none.
fn ec_poll(io: &mut Io<'_>, base: u16, want: impl Fn(u8) -> bool) -> LpcResult<Option<u8>> {
    let started = io.clock().now();
    loop {
        let status = regs::ec_read(io, base, ec::STATUS)?;
        if want(status) {
            return Ok(Some(status));
        }
        if io.clock().now().duration_since(started) >= ec::LIMIT {
            return Ok(None);
        }
        io.sleep(ec::POLL);
    }
}

/// Open question 50: a phase found open at step 1 is used only if it stays open
/// for the whole second it is watched.
fn ec_stays_open(io: &mut Io<'_>, base: u16) -> LpcResult<bool> {
    let started = io.clock().now();
    loop {
        io.sleep(ec::POLL);
        if !ec::phase_open(regs::ec_read(io, base, ec::STATUS)?) {
            return Ok(false);
        }
        if io.clock().now().duration_since(started) >= ec::WATCH_OPEN {
            return Ok(true);
        }
    }
}

/// Step 2: 0xCF8 bit 3 and 0xA01 bit 7 both clear, read every 1 ms for at most
/// 1 s. `Err(request)`: not idle, and whether 0xA01 bit 7 read set at the end.
fn ec_idle(io: &mut Io<'_>, base: u16) -> LpcResult<Result<(), bool>> {
    let started = io.clock().now();
    loop {
        let status = regs::ec_read(io, base, ec::STATUS)?;
        let request = regs::ec_read(io, base, ec::REQUEST)?;
        if status & ec::PHASE == 0 && request & ec::REQUEST_BIT == 0 {
            return Ok(Ok(()));
        }
        if io.clock().now().duration_since(started) >= ec::LIMIT {
            return Ok(Err(request & ec::REQUEST_BIT != 0));
        }
        io.sleep(ec::POLL);
    }
}

/// One configuration transaction for `channel` (7.3.3.1 steps 1 to 8). `Ok(false)`:
/// a new duty found the bit clear inside the phase and left the manual-mode
/// register alone. Every error once step 4 has begun says that the channel may
/// have changed ([`after_write`]).
fn ec_transaction(io: &mut Io<'_>, base: u16, channel: u8, step: EcStep) -> LpcResult<bool> {
    let (manual_reg, bit) = ec::manual_of(channel);
    let Some(command_reg) = ec::command_of(channel) else {
        return Err(LpcError::NotDriven(format!(
            "channel {channel} has no command register Candela writes"
        )));
    };
    let mut written = false;
    ec_attempts(io, base, step, (command_reg, manual_reg, bit), &mut written)
        .map_err(|e| if written { after_write(e) } else { e })
}

/// Steps 1 to 8 of [`ec_transaction`]; `written` is set when step 4 begins.
fn ec_attempts(
    io: &mut Io<'_>,
    base: u16,
    step: EcStep,
    (command_reg, manual_reg, bit): (u16, u16, u8),
    written: &mut bool,
) -> LpcResult<bool> {
    let mut failure = Engine::Lost;
    for _ in 0..ec::ATTEMPTS {
        // 1. A phase already open is used only if nobody finishes it (question 50).
        let status = regs::ec_read(io, base, ec::STATUS)?;
        let open = ec::phase_open(status) && ec_stays_open(io, base)?;
        if !open {
            // 2. Idle.
            if let Err(request) = ec_idle(io, base)? {
                return Err(engine(Engine::NotIdle { request }, *written));
            }
            // 3. The request, by a read-modify-write.
            let request = regs::ec_read(io, base, ec::REQUEST)?;
            if request & ec::REQUEST_BIT != 0 {
                return Err(engine(Engine::NotIdle { request: true }, *written));
            }
            regs::ec_write(io, base, ec::REQUEST, request | ec::REQUEST_BIT)?;
            io.sleep(ec::SETTLE);
            if ec_poll(io, base, ec::phase_open)?.is_none() {
                return Err(engine(Engine::NoPhase, *written));
            }
        }
        // 4. The step's writes (from here on the channel may have changed).
        *written = true;
        let mut held = true;
        match step {
            EcStep::TakeOver(duty) => {
                regs::ec_write(io, base, command_reg, duty)?;
                let m = regs::ec_read(io, base, manual_reg)?;
                regs::ec_write(io, base, manual_reg, m | bit)?;
            }
            EcStep::Duty(duty) => {
                regs::ec_write(io, base, command_reg, duty)?;
                let m = regs::ec_read(io, base, manual_reg)?;
                if m & bit == 0 {
                    held = false;
                } else {
                    regs::ec_write(io, base, manual_reg, m)?;
                }
            }
            EcStep::HandBack { manual, command } => {
                regs::ec_write(io, base, command_reg, command)?;
                let m = regs::ec_read(io, base, manual_reg)?;
                regs::ec_write(io, base, manual_reg, if manual { m | bit } else { m & !bit })?;
            }
        }
        // 5. Still open?
        if !ec::phase_open(regs::ec_read(io, base, ec::STATUS)?) {
            failure = Engine::Lost;
            continue;
        }
        // 6. Done, by a read-modify-write.
        let request = regs::ec_read(io, base, ec::REQUEST)?;
        regs::ec_write(io, base, ec::REQUEST, request | ec::DONE_BIT)?;
        io.sleep(ec::SETTLE);
        let checked = ec::CHECKED | ec::LOCKED;
        let Some(status) = ec_poll(io, base, |s| s & checked == checked)? else {
            return Err(engine(Engine::NoAnswer, true));
        };
        // 7. Rejected?
        if status & ec::REJECTED != 0 {
            failure = Engine::Rejected;
            continue;
        }
        return Ok(held);
    }
    // 8. Three attempts.
    Err(engine(failure, *written))
}

/// An error after a header's first write (any chip): the header may have changed,
/// so the caller hands it back as after a setting that didn't hold. A read-back
/// that differed says so already.
pub(crate) fn after_write(e: LpcError) -> LpcError {
    match e {
        LpcError::Engine { what, .. } => engine(what, true),
        e @ (LpcError::ReadBack { .. } | LpcError::Written(_)) => e,
        other => LpcError::Written(Box::new(other)),
    }
}

/// 7.3.3.1 identity point 5: the channel's presence bit reads set.
pub(crate) fn ec_present(io: &mut Io<'_>, base: u16, map: EcMap, channel: u8) -> LpcResult<bool> {
    match ec::presence_of(map, channel) {
        Some(reg) if map.drives(channel) => Ok(regs::ec_read(io, base, reg)? & 0x80 != 0),
        _ => Ok(false),
    }
}

/// The manual bit and command byte of `channel` (7.3.3.1's rescue).
pub(crate) fn ec_state(io: &mut Io<'_>, base: u16, channel: u8) -> LpcResult<(bool, u8)> {
    let (manual_reg, bit) = ec::manual_of(channel);
    let Some(command_reg) = ec::command_of(channel) else {
        return Err(LpcError::NotDriven(format!(
            "channel {channel} has no command register Candela writes"
        )));
    };
    let m = regs::ec_read(io, base, manual_reg)?;
    let c = regs::ec_read(io, base, command_reg)?;
    Ok((m & bit != 0, c))
}

/// Arms `channel` from what was saved (the gate checks the map and the presence
/// bit read in this hold).
pub(crate) fn ec_arm(io: &mut Io<'_>, saved: Saved, lowest: u8) -> LpcResult<()> {
    let Saved::Ec {
        channel,
        manual,
        command,
        ..
    } = saved
    else {
        return Err(wrong_saved());
    };
    io.gate
        .arm_ec(Armed::Ec {
            channel,
            saved_manual: manual,
            saved_command: command,
            lowest,
        })
        .map_err(LpcError::Refused)
}

/// Step 9: the manual bit and the command read back as written.
fn ec_read_back(io: &mut Io<'_>, base: u16, channel: u8, duty: u8) -> LpcResult<u8> {
    let (manual_reg, bit) = ec::manual_of(channel);
    let m = regs::ec_read(io, base, manual_reg)?;
    if m & bit == 0 {
        return Err(LpcError::ReadBack {
            register: manual_reg,
            wrote: m | bit,
            read: m,
        });
    }
    let command_reg = ec::command_of(channel).unwrap_or(ec::COMMAND);
    let c = regs::ec_read(io, base, command_reg)?;
    if c != duty {
        return Err(LpcError::ReadBack {
            register: command_reg,
            wrote: duty,
            read: c,
        });
    }
    Ok(c)
}

/// W2, W3, W7: takes over `channel` of a board of map `map` and customer id
/// `customer` at `duty`. The saved bytes go to disk before the transaction.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ec_take_over(
    io: &mut Io<'_>,
    base: u16,
    map: EcMap,
    customer: u16,
    channel: u8,
    duty: u8,
    lowest: u8,
    decide: Decide<'_>,
) -> LpcResult<Taken> {
    // 1. The customer id is still the one the map came from.
    let (high, low) = regs::ec_word(io, base, ec::CUSTOMER)?;
    let now = u16::from(high) << 8 | u16::from(low);
    if now != customer {
        return Err(LpcError::Wrong(format!(
            "the chip's customer id reads 0x{now:04X}, not 0x{customer:04X}"
        )));
    }
    // 2. The channel is present.
    if !ec_present(io, base, map, channel)? {
        return Err(LpcError::NotDriven(format!(
            "header {} isn't present on this board",
            channel + 1
        )));
    }
    // 3. Its manual bit and command, saved.
    let (manual, command) = ec_state(io, base, channel)?;
    let read = Saved::Ec {
        map,
        channel,
        manual,
        command,
        customer,
    };
    let saved = decide(read, manual).map_err(LpcError::NotSaved)?;
    if !matches!(saved, Saved::Ec { channel: c, .. } if c == channel) {
        return Err(wrong_saved());
    }
    ec_arm(io, saved, lowest)?;
    // Steps 4 to 12 of W2, then the read-back (13).
    ec_transaction(io, base, channel, EcStep::TakeOver(duty))?;
    let back = ec_read_back(io, base, channel, duty).map_err(after_write)?;
    Ok(Taken {
        saved,
        now: Some(back),
        manual: Some(true),
    })
}

/// W4: a new duty. A bit found clear inside the phase is the board's or another
/// program's (7.8): the manual-mode register isn't written and the step fails.
pub(crate) fn ec_set(io: &mut Io<'_>, base: u16, channel: u8, duty: u8) -> LpcResult<()> {
    // Before the request, in the same hold: a bit read clear means the board or
    // another program took the header back, so no transaction starts.
    let (manual_reg, bit) = ec::manual_of(channel);
    if regs::ec_read(io, base, manual_reg)? & bit == 0 {
        return Err(LpcError::TakenBack);
    }
    if !ec_transaction(io, base, channel, EcStep::Duty(duty))? {
        return Err(LpcError::NotDriven(TAKEN_BACK.into()));
    }
    // The read-back, in Candela's own hold right after its accepted change (the
    // lead's decision): a bit read clear is the board's or another program's
    // (7.8); a command read back different with the bit still set is handed back.
    match ec_read_back(io, base, channel, duty) {
        Ok(_) => Ok(()),
        Err(LpcError::ReadBack { register, .. }) if register == manual_reg => {
            Err(LpcError::TakenBack)
        }
        Err(e @ LpcError::ReadBack { .. }) => Err(LpcError::Written(Box::new(e))),
        Err(e) => Err(after_write(e)),
    }
}

/// Why a new duty wasn't set on the EC layout.
pub(crate) const TAKEN_BACK: &str =
    "the board or another program took this header back; Candela didn't set it to manual again";

/// W5: the saved command and bit; then only the bit is read back.
pub(crate) fn ec_hand_back(io: &mut Io<'_>, base: u16, channel: u8, saved: Saved) -> LpcResult<()> {
    let Saved::Ec {
        manual, command, ..
    } = saved
    else {
        return Err(wrong_saved());
    };
    ec_transaction(io, base, channel, EcStep::HandBack { manual, command })?;
    let (manual_reg, bit) = ec::manual_of(channel);
    let m = regs::ec_read(io, base, manual_reg)?;
    if (m & bit != 0) != manual {
        return Err(LpcError::ReadBack {
            register: manual_reg,
            wrote: if manual { m | bit } else { m & !bit },
            read: m,
        });
    }
    Ok(())
}

/// 7.5's failure path on the EC layout: a transaction for manual at 255, only for
/// an armed channel.
pub(crate) fn ec_full(io: &mut Io<'_>, base: u16, channel: u8) -> LpcResult<()> {
    if !matches!(io.gate.armed(channel + 1), Some(Armed::Ec { .. })) {
        return Err(LpcError::Refused("the header isn't armed".into()));
    }
    ec_transaction(io, base, channel, EcStep::TakeOver(0xFF))?;
    ec_read_back(io, base, channel, 0xFF).map(|_| ())
}

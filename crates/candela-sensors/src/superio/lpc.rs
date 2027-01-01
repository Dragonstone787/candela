//! One LpcIO module instance bound to one port pair (3.1), the ISA mutex (3.5)
//! and the allow-list ([`super::gate`]): the only code that calls the module.
//!
//! Every access happens inside [`Lpc::hold`], which takes the mutex for one
//! complete step (an unlock-read-lock, one reading round, one take-over or one
//! hand-back), never longer, and gives up after [`HOLD_WAIT`]. Inside, [`Io`] runs
//! the module's functions; `superio_outb` and `pio_outb` pass the gate first.

use super::Clock;
use super::gate::Gate;
use candela_smbus::pawnio::{E_ACCESSDENIED, PawnIoExec};
use candela_smbus::sysmutex::{Acquired, SystemMutex};
use std::time::Duration;

/// The mutex Windows monitoring programs hold around Super I/O accesses.
pub(crate) const ISA_MUTEX_NAME: &str = "Global\\Access_ISABUS.HTP.Method";
/// How long a step waits for the mutex (3.5).
pub(crate) const HOLD_WAIT: Duration = candela_smbus::sysmutex::LOCK_TIMEOUT;

/// What a refused port means for people. Which call and port, and that the module
/// is the PawnIO.Modules release Candela ships, go to the log (and so to a problem
/// report); a newer release may not cure it (3.1, open question 33).
pub(crate) const DENIED: &str = "Candela can't read this board's fan chip: PawnIO doesn't allow access to its address";
/// Said after [`DENIED`] where Candela hadn't taken a fan of the board yet.
pub(crate) const BOARD_KEEPS: &str = "Its fans stay under the board's control.";
const SELECT_SLOT: &str = "ioctl_select_slot";
const FIND_BARS: &str = "ioctl_find_bars";
const SUPERIO_INB: &str = "ioctl_superio_inb";
const SUPERIO_INW: &str = "ioctl_superio_inw";
const SUPERIO_OUTB: &str = "ioctl_superio_outb";
const PIO_INB: &str = "ioctl_pio_inb";
const PIO_OUTB: &str = "ioctl_pio_outb";

/// Why an access failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LpcError {
    /// Another program held the mutex for longer than [`HOLD_WAIT`].
    Busy,
    /// The module refused a port (often PawnIO 0.2.12's base problem, 3.1; or a
    /// base `find_bars` opened no window for, open question 33).
    Denied(String),
    /// The module failed with another status (3.1: treated alike).
    Failed(String),
    /// The allow-list refused a write: a bug, never sent.
    Refused(String),
    /// The ITE index port didn't give the register back twice (3.3).
    Echo(u8),
    /// The chip answered with something that doesn't fit (a vendor id, an id).
    Wrong(String),
    /// A header's saved bytes couldn't be put on disk: nothing was written.
    NotSaved(String),
    /// A mode, control, duty or 0x13 write read back as something else inside its
    /// hold (open question 42): the firmware or another program in between.
    ReadBack { register: u16, wrote: u8, read: u8 },
    /// Candela doesn't drive this header (nothing was written): why.
    NotDriven(String),
    /// The EC layout's fan engine didn't take a change (7.3.3.1); `written`: a
    /// command or manual bit of the channel may have gone out before.
    Engine { what: Engine, written: bool },
    /// Another error after the first write of a take-over or a change: the header
    /// may have changed, so it counts as a setting that didn't hold.
    Written(Box<LpcError>),
    /// A new duty of the EC layout: the channel's manual bit read clear before the
    /// request (nothing was written) or in the read-back right after Candela's
    /// accepted change; Candela stops writing the header (7.8).
    TakenBack,
}

/// How a configuration transaction of the EC layout failed (7.3.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Engine {
    /// Step 2: the engine wasn't idle within 1 s; `request`: 0xA01 bit 7 read
    /// set, a request no program finished (open question 49).
    NotIdle { request: bool },
    /// Step 3: no phase opened within 1 s of Candela's request, which is left set.
    NoPhase,
    /// Step 5: the phase closed before done, at every attempt.
    Lost,
    /// Step 6: done got no answer within 1 s.
    NoAnswer,
    /// Step 7: the firmware rejected the configuration at every attempt.
    Rejected,
    /// The EC page port stayed busy for 500 ms before a write.
    PageBusy,
    /// After a sleep or a new open, no reading round yet (open question 47 point 8).
    NotRead,
}

impl Engine {
    /// The firmware didn't answer: a further transaction (such as the "manual
    /// 255" of 7.5) isn't sent after this (7.3.3.1's rescue).
    pub(crate) fn silent(self) -> bool {
        matches!(
            self,
            Engine::NotIdle { request: true } | Engine::NoPhase | Engine::NoAnswer
        )
    }
}

impl std::fmt::Display for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Engine::NotIdle { request: false } => {
                "the board's fan engine stayed busy for 1 s (another program may be changing it)"
            }
            Engine::NotIdle { request: true } => {
                "the board's fan engine has a change pending that no program finished, so no program can change these headers now"
            }
            Engine::NoPhase => {
                "the board's fan engine didn't answer Candela's request within 1 s; the request may stay pending"
            }
            Engine::Lost => "the board's fan engine ended each change before Candela finished it",
            Engine::NoAnswer => "the board's fan engine didn't confirm the change within 1 s",
            Engine::Rejected => "the board refused manual control of this header",
            Engine::PageBusy => "the chip's page port stayed busy for 500 ms",
            Engine::NotRead => {
                "the chip hasn't been read since it was opened; the header is taken only after a reading"
            }
        })
    }
}

impl std::fmt::Display for LpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LpcError::Busy => {
                f.write_str("another program kept the ISA mutex for more than 250 ms")
            }
            LpcError::Denied(_) => f.write_str(DENIED),
            LpcError::Failed(what) => write!(f, "the LpcIO module failed: {what}"),
            LpcError::Refused(why) => f.write_str(why),
            LpcError::Echo(reg) => write!(
                f,
                "the chip's index port didn't give register 0x{reg:02X} back (another program in between)"
            ),
            LpcError::Wrong(what) => f.write_str(what),
            LpcError::NotSaved(why) => write!(f, "{why}; nothing was written to the header"),
            LpcError::ReadBack {
                register,
                wrote,
                read,
            } => write!(
                f,
                "register 0x{register:03X} read 0x{read:02X} back after Candela wrote 0x{wrote:02X} (the firmware or another program in between)"
            ),
            LpcError::NotDriven(why) => f.write_str(why),
            LpcError::Engine {
                what,
                written: false,
            } => write!(f, "{what}; nothing was written to the header"),
            LpcError::Engine { what, written: true } => write!(f, "{what}"),
            LpcError::Written(e) => write!(f, "{e}"),
            LpcError::TakenBack => f.write_str(super::control::TAKEN_BACK),
        }
    }
}

pub(crate) type LpcResult<T> = Result<T, LpcError>;

/// One module instance, its slot, the mutex and the gate.
pub(crate) struct Lpc {
    exec: Box<dyn PawnIoExec>,
    mutex: Box<dyn SystemMutex>,
    pub(crate) gate: Gate,
    slot: u8,
}

impl Lpc {
    pub(crate) fn new(exec: Box<dyn PawnIoExec>, mutex: Box<dyn SystemMutex>, slot: u8) -> Self {
        Self {
            exec,
            mutex,
            gate: Gate::new(slot),
            slot,
        }
    }

    /// Runs one step with the mutex held, released whatever `f` returns. If the
    /// mutex isn't had within `wait`, `f` doesn't run.
    pub(crate) fn hold<T>(
        &mut self,
        clock: &dyn Clock,
        wait: Duration,
        f: impl FnOnce(&mut Io<'_>) -> LpcResult<T>,
    ) -> LpcResult<T> {
        match self.mutex.acquire(wait) {
            Ok(Acquired::Clean) => {}
            Ok(Acquired::Abandoned) => {
                tracing::warn!("another program exited while holding the ISA mutex; continuing")
            }
            Err(_) => return Err(LpcError::Busy),
        }
        self.gate.begin_hold();
        let mut io = Io {
            exec: self.exec.as_mut(),
            gate: &mut self.gate,
            slot: self.slot,
            clock,
        };
        let result = f(&mut io);
        self.mutex.release();
        result
    }
}

/// The module's functions inside one hold.
pub(crate) struct Io<'a> {
    exec: &'a mut dyn PawnIoExec,
    pub(crate) gate: &'a mut Gate,
    slot: u8,
    clock: &'a dyn Clock,
}

impl Io<'_> {
    fn call(&mut self, function: &'static str, input: &[u64], output: &mut [u64]) -> LpcResult<()> {
        match self.exec.execute(function, input, output) {
            Ok(_) => Ok(()),
            Err(hr) if hr as u32 == E_ACCESSDENIED => {
                let what = format!("{} {:X?}: access denied", function.trim_start_matches("ioctl_"), input);
                tracing::warn!("motherboard: the PawnIO LpcIO module (the release Candela ships) refuses {what}");
                Err(LpcError::Denied(what))
            }
            Err(hr) => Err(LpcError::Failed(format!(
                "{} {:X?}: 0x{:08X}",
                function.trim_start_matches("ioctl_"),
                input,
                hr as u32
            ))),
        }
    }

    pub(crate) fn clock(&self) -> &dyn Clock {
        self.clock
    }

    pub(crate) fn index_port(&self) -> u16 {
        self.gate.index_port()
    }

    /// Binds the instance to its port pair (and empties its windows).
    pub(crate) fn select_slot(&mut self) -> LpcResult<()> {
        let slot = u64::from(self.slot);
        self.call(SELECT_SLOT, &[slot], &mut [])
    }

    /// Rebuilds the module's list of windows from the unlocked chip.
    pub(crate) fn find_bars(&mut self) -> LpcResult<()> {
        let r = self.call(FIND_BARS, &[], &mut []);
        self.gate.saw_find_bars();
        r
    }

    pub(crate) fn config_byte(&mut self, reg: u8) -> LpcResult<u8> {
        let mut out = [0u64; 1];
        self.call(SUPERIO_INB, &[u64::from(reg)], &mut out)?;
        let v = out[0] as u8;
        self.gate.saw_config_byte(reg, v);
        Ok(v)
    }

    /// `reg` (high byte) and `reg + 1`.
    pub(crate) fn config_word(&mut self, reg: u8) -> LpcResult<u16> {
        let mut out = [0u64; 1];
        self.call(SUPERIO_INW, &[u64::from(reg)], &mut out)?;
        let v = out[0] as u16;
        self.gate.saw_config_word(reg, v);
        Ok(v)
    }

    pub(crate) fn set_config(&mut self, reg: u8, value: u8) -> LpcResult<()> {
        self.gate.config(reg, value).map_err(LpcError::Refused)?;
        self.call(SUPERIO_OUTB, &[u64::from(reg), u64::from(value)], &mut [])
    }

    /// Key or lock bytes to the slot's index port.
    pub(crate) fn key(&mut self, bytes: &[u8]) -> LpcResult<()> {
        let port = self.index_port();
        for &b in bytes {
            self.outb(port, b)?;
        }
        Ok(())
    }

    pub(crate) fn inb(&mut self, port: u16) -> LpcResult<u8> {
        let mut out = [0u64; 1];
        self.call(PIO_INB, &[u64::from(port)], &mut out)?;
        let v = out[0] as u8;
        self.gate.saw_port(port, v);
        Ok(v)
    }

    pub(crate) fn outb(&mut self, port: u16, value: u8) -> LpcResult<()> {
        self.gate.port(port, value).map_err(LpcError::Refused)?;
        self.call(PIO_OUTB, &[u64::from(port), u64::from(value)], &mut [])
    }

    pub(crate) fn sleep(&self, d: Duration) {
        self.clock.sleep(d);
    }
}

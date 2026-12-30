//! Opening one port pair (7.1 step 2) and checking the chip found there (7.1
//! step 3, section 5).
//!
//! The configuration-space step runs in one mutex hold: the id read without a
//! key, the Nuvoton/Fintek key, the ITE key, the hardware monitor's device, its
//! activation, base and lock, the pin configuration of classic Nuvoton chips,
//! `find_bars`, and the lock again. Whatever goes wrong after a key, the chip is
//! locked again before the hold ends, unless it was found unlocked (3.2).
//!
//! Two choices where the description leaves room:
//!
//! - The id is read as a word (`superio_inw [0x20]`), as section 7.1 step 2.1,
//!   G2 and G7 do it; G1 reads the byte (open question 13).
//! - At 0x4E the ITE key goes out only to a chip whose id read 0xFFFF without a
//!   key, as the Linux driver does, so that a chip already unlocked whose id
//!   isn't in the table never gets it (3.2, open question 24).
//! - After Candela's own ITE key at 0x4E, configuration mode is left again (0x02
//!   ← 0x02) as both Linux drivers do, unless the id read after the key is a
//!   second chip's (0x8790, 0x8733, 0x8695), the bridge's (0x8883) or 0xFFFF: the
//!   lead's decision on open question 44. A chip found unlocked is never left.
//!
//! The I/O lock (0x28 bit 4) of classic chips from the NCT6791D on: by the
//! project lead's decision on open question 2, Candela clears it on Windows,
//! bit 4 alone by a read-modify-write, only when it reads set, and reads it back.

use super::chips::{self, BoardName, Chip, FINTEK_VENDOR, IT8883, Layout, Pins};
use super::gate::{
    ITE_GPIO_DEVICE, ITE_KEY_2E, ITE_KEY_4E, LEAVE, LOCK_BIT, LOCK_REGISTER, NUVOTON_KEY,
    PIN_DEVICE, STAY_AT_4E,
};
use super::lpc::{Io, LpcError, LpcResult};
use super::regs::{self, ec, ite};
use std::time::Duration;

/// Classic Nuvoton pin registers (10.2), read while the chip is unlocked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PinRegs {
    pub r1a: u8,
    pub r1b: u8,
    pub r1c: u8,
    pub r1d: u8,
    pub r2a: u8,
    pub r2b: u8,
    pub r2d: u8,
    pub r2f: u8,
    /// 0xE6 of device 0x0B.
    pub e6: u8,
    /// 0xE0, 0xEB, 0xED of device 0x12.
    pub e0: u8,
    pub eb: u8,
    pub ed: u8,
}

fn bit(v: u8, n: u8) -> bool {
    v >> n & 1 != 0
}

impl PinRegs {
    /// Which fans and outputs (1 to 7) are wired to pins, by the rules of 10.2.
    pub(crate) fn present(&self, pins: Pins) -> ([bool; 7], [bool; 7]) {
        let p = self;
        let mut fans = [true, true, false, false, false, false, false];
        let mut outs = fans;
        let six = match pins {
            Pins::Nct6799 => true,
            Pins::Nct6798 => false,
            Pins::Guess | Pins::None => return (fans, outs),
        };
        fans[2] = !bit(p.r1c, 5);
        outs[2] = !bit(p.r1c, 0);
        outs[3] = !bit(p.r1c, 1);
        outs[4] = !bit(p.r1c, 2);
        // NCT6799D: fans 4 and 5 when the bits are set; NCT6798D: when clear.
        fans[3] = bit(p.r1c, 6) == six;
        fans[4] = bit(p.r1c, 7) == six;
        if six {
            fans[5] = (!bit(p.r1b, 0) && bit(p.e0, 3))
                || bit(p.e6, 5)
                || bit(p.eb, 5)
                || (!bit(p.r2f, 7) && bit(p.r2a, 4));
            fans[6] = bit(p.r1b, 5) || (!bit(p.r2f, 0) && !bit(p.r2b, 2)) || bit(p.eb, 3);
            outs[5] = (!bit(p.r1b, 0) && bit(p.e0, 4))
                || (!bit(p.r2f, 7) && !bit(p.ed, 2) && bit(p.r2a, 3))
                || (bit(p.eb, 4) && !bit(p.r2a, 0))
                || bit(p.e6, 3);
            outs[6] = (!bit(p.r2f, 0) && !bit(p.r1d, 2) && !bit(p.r1d, 3))
                || bit(p.eb, 2)
                || bit(p.r2d, 7);
        } else {
            fans[5] = (!bit(p.r1b, 0) && bit(p.e0, 3)) || bit(p.r2a, 4) || bit(p.eb, 5);
            fans[6] = bit(p.r1b, 5) || !bit(p.r2b, 2) || bit(p.eb, 3);
            outs[5] = (!bit(p.r1b, 0) && bit(p.e0, 4))
                || (!bit(p.ed, 2) && bit(p.r2a, 3))
                || (bit(p.eb, 4) && !bit(p.r2a, 0));
            outs[6] = (!bit(p.r1d, 2) && !bit(p.r1d, 3)) || bit(p.r2d, 7) || bit(p.eb, 2);
        }
        (fans, outs)
    }
}

/// A chip found at a port pair, before its identity check.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub slot: u8,
    /// The chip as it is on this board (its name may depend on the board, 2.6).
    pub chip: Chip,
    /// Nuvoton: id << 8 | revision; ITE and Fintek: the id word.
    pub id: u16,
    /// ITE: the chip version (0x22, low nibble).
    pub version: Option<u8>,
    pub base: u16,
    /// A second ITE chip that was unlocked already: never locked, never keyed.
    pub found_unlocked: bool,
    /// The firmware had set the I/O lock and Candela cleared it.
    pub unlocked_monitor: bool,
    pub pins: Option<PinRegs>,
    /// The IT8613E: configuration registers 0x27 and 0x29 with device 0x07
    /// selected (open question 39).
    pub ite_pins: Option<(u8, u8)>,
}

impl Found {
    pub(crate) fn port(&self) -> u16 {
        if self.slot == 0 { 0x2E } else { 0x4E }
    }
}

/// What one port pair holds.
#[derive(Clone, Debug)]
pub(crate) enum Probe {
    /// No chip the tables know answered.
    Nothing,
    /// The IT8883 bridge answered at 0x4E (2.6): nothing more goes to this slot.
    Bridge,
    /// A chip that can be read once its identity is checked.
    Chip(Box<Found>),
    /// A chip that answered but isn't read: its name and why.
    Unusable { name: String, why: String },
}

/// A base address read twice: valid when both agree, with the low three bits
/// cleared first (3.1), it is at least 0x100 and its value AND 0xF007 is 0 (3.2).
pub(crate) fn valid_base(first: u16, second: u16) -> Option<u16> {
    let (a, b) = (first & !7, second & !7);
    (a == b && a >= 0x100 && a & 0xF007 == 0).then_some(a)
}

/// How a chip is locked again.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Relock {
    /// 0xAA to the index port.
    Nuvoton,
    /// 0x02 ← 0x02: at 0x2E, and at 0x4E after Candela's own key (open question
    /// 44).
    Ite,
    /// Found unlocked, or a second ITE chip: never.
    Never,
}

/// Runs `f` and then locks the chip again, also when `f` failed.
fn then_lock(
    io: &mut Io<'_>,
    relock: Relock,
    f: impl FnOnce(&mut Io<'_>) -> LpcResult<Probe>,
) -> LpcResult<Probe> {
    let result = f(io);
    let locked = match relock {
        Relock::Nuvoton => io.key(&[LEAVE]),
        Relock::Ite => io.set_config(0x02, 0x02),
        Relock::Never => Ok(()),
    };
    match (result, locked) {
        (Ok(p), Ok(())) => Ok(p),
        (Err(e), _) | (Ok(_), Err(e)) => Err(e),
    }
}

/// The configuration-space step for this hold's slot (7.1 step 2). `may_clear`:
/// the project lead's decision on the I/O lock applies (Windows).
pub(crate) fn open_slot(
    io: &mut Io<'_>,
    slot: u8,
    board: &BoardName,
    may_clear: bool,
) -> LpcResult<Probe> {
    io.gate.forget_chip();
    io.select_slot()?;
    // 1. Without any key: a known ITE id is a chip found unlocked.
    let keyless = io.config_word(0x20)?;
    if let Some(chip) = chips::ite_chip_of(keyless) {
        let chip = chips::on_board(chip, board);
        return monitor(io, slot, chip, keyless, true, may_clear);
    }
    if slot == 1 && keyless == IT8883 {
        io.gate.set_bridge();
        return Ok(Probe::Bridge);
    }
    // 2. The Nuvoton / Fintek key.
    io.key(&NUVOTON_KEY)?;
    let found = then_lock(io, Relock::Nuvoton, |io| {
        let id = io.config_byte(0x20)?;
        if id == 0x00 || id == 0xFF {
            return Ok(Probe::Nothing);
        }
        let revision = io.config_byte(0x21)?;
        let word = u16::from(id) << 8 | u16::from(revision);
        if let Some(chip) = chips::nuvoton(id, revision) {
            return monitor(
                io,
                slot,
                chips::on_board(chip, board),
                word,
                false,
                may_clear,
            );
        }
        if let Some(chip) = chips::fintek_chip(word) {
            let vendor = io.config_word(0x23)?;
            if vendor == FINTEK_VENDOR {
                return monitor(
                    io,
                    slot,
                    chips::on_board(chip, board),
                    word,
                    false,
                    may_clear,
                );
            }
        }
        Ok(Probe::Nothing)
    })?;
    if !matches!(found, Probe::Nothing) {
        return Ok(found);
    }
    // 3. The ITE key (0xAA went out above).
    if slot == 1 && keyless != 0xFFFF {
        return Ok(Probe::Nothing);
    }
    io.key(if slot == 0 { &ITE_KEY_2E } else { &ITE_KEY_4E })?;
    let word = match io.config_word(0x20) {
        Ok(w) => w,
        Err(e) => {
            // Locked again at 0x2E as always; at 0x4E, with no id, nothing is sent.
            if slot == 0 {
                let _ = io.set_config(0x02, 0x02);
            }
            return Err(e);
        }
    };
    // At 0x4E: left again unless a second chip, the bridge or nothing answered
    // (open question 44).
    let relock = if slot == 0 || !STAY_AT_4E.contains(&word) {
        Relock::Ite
    } else {
        Relock::Never
    };
    then_lock(io, relock, |io| {
        match chips::ite_chip_of(word) {
            Some(chip) => monitor(
                io,
                slot,
                chips::on_board(chip, board),
                word,
                false,
                may_clear,
            ),
            None if slot == 1 && word == IT8883 => {
                io.gate.set_bridge();
                Ok(Probe::Bridge)
            }
            None => Ok(Probe::Nothing),
        }
    })
}

/// Steps 4 and 5: the hardware monitor's device, activation, base, lock, pins and
/// window.
fn monitor(
    io: &mut Io<'_>,
    slot: u8,
    chip: Chip,
    id: u16,
    found_unlocked: bool,
    may_clear: bool,
) -> LpcResult<Probe> {
    io.gate.identify(chip, found_unlocked);
    let unusable = |why: String| {
        Ok(Probe::Unusable {
            name: chip.name.to_string(),
            why,
        })
    };
    let version = if chip.layout == Layout::Ite {
        Some(io.config_byte(0x22)? & 0x0F)
    } else {
        None
    };
    if !chip.layout.readable() {
        return unusable("Candela knows this chip by name only".into());
    }
    io.set_config(0x07, chip.device)?;
    let active = io.config_byte(0x30)? & 1 != 0;
    let first = io.config_word(0x60)?;
    io.sleep(Duration::from_millis(1));
    let second = io.config_word(0x60)?;
    let mut base = valid_base(first, second);
    if base.is_none() && chip.nct6701 {
        let a = io.config_word(0x64)?;
        io.sleep(Duration::from_millis(1));
        let b = io.config_word(0x64)?;
        base = valid_base(a, b);
    }
    let lock = if chip.lock_bit && !found_unlocked {
        Some(io.config_byte(LOCK_REGISTER)?)
    } else {
        None
    };
    if !active {
        return unusable(
            "the hardware monitor is switched off (its logical device isn't active); Candela doesn't switch it on"
                .into(),
        );
    }
    let Some(base) = base else {
        return unusable(format!(
            "its hardware monitor has no valid base address (read 0x{first:04X} and 0x{second:04X})"
        ));
    };
    let mut unlocked_monitor = false;
    if let Some(lock) = lock.filter(|l| l & LOCK_BIT != 0) {
        if !may_clear {
            return unusable(
                "the board's firmware locked the hardware monitor (register 0x28 bit 4)".into(),
            );
        }
        io.set_config(LOCK_REGISTER, lock & !LOCK_BIT)?;
        tracing::warn!(
            "{} at 0x{:02X}: the board's firmware had locked the hardware monitor; Candela cleared the lock (register 0x28 bit 4)",
            chip.name,
            if slot == 0 { 0x2E } else { 0x4E }
        );
        if io.config_byte(LOCK_REGISTER)? & LOCK_BIT != 0 {
            return unusable(
                "the board's firmware locked the hardware monitor and it stays locked".into(),
            );
        }
        unlocked_monitor = true;
    }
    let pins = match chip.pins {
        Pins::Nct6799 | Pins::Nct6798 => Some(read_pins(io, chip.device)?),
        Pins::Guess | Pins::None => None,
    };
    let ite_pins = if chip.ite.is_some_and(|p| p.gpio_pins) {
        io.set_config(0x07, ITE_GPIO_DEVICE)?;
        let r27 = io.config_byte(ite::PINS_27)?;
        let r29 = io.config_byte(ite::PINS_29)?;
        io.set_config(0x07, chip.device)?;
        Some((r27, r29))
    } else {
        None
    };
    if let Err(e) = io.find_bars() {
        return unusable(format!(
            "PawnIO's LpcIO module opened no window for it ({e})"
        ));
    }
    io.set_config(0x07, chip.device)?;
    io.gate.set_window(base);
    Ok(Probe::Chip(Box::new(Found {
        slot,
        chip,
        id,
        version,
        base,
        found_unlocked,
        unlocked_monitor,
        pins,
        ite_pins,
    })))
}

/// The pin configuration (10.2): global registers and 0xE6 with the hardware
/// monitor selected, then device 0x12's.
fn read_pins(io: &mut Io<'_>, device: u8) -> LpcResult<PinRegs> {
    let mut p = PinRegs {
        r1a: io.config_byte(0x1A)?,
        r1b: io.config_byte(0x1B)?,
        r1c: io.config_byte(0x1C)?,
        r1d: io.config_byte(0x1D)?,
        r2a: io.config_byte(0x2A)?,
        r2b: io.config_byte(0x2B)?,
        r2d: io.config_byte(0x2D)?,
        r2f: io.config_byte(0x2F)?,
        e6: io.config_byte(0xE6)?,
        ..PinRegs::default()
    };
    io.set_config(0x07, PIN_DEVICE)?;
    p.e0 = io.config_byte(0xE0)?;
    p.eb = io.config_byte(0xEB)?;
    p.ed = io.config_byte(0xED)?;
    io.set_config(0x07, device)?;
    Ok(p)
}

/// What the identity check learned besides "it is the chip".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Identity {
    /// EC layout: customer id, firmware version and build date (10.1).
    pub customer: Option<u16>,
    pub firmware: Option<(u8, u8)>,
    pub built: Option<(u8, u8, u8)>,
}

/// Step 3: the identity check of section 5, outside configuration mode. `Ok(Err)`
/// says why the chip isn't trusted.
pub(crate) fn check_identity(
    io: &mut Io<'_>,
    found: &Found,
) -> LpcResult<Result<Identity, String>> {
    let base = found.base;
    match found.chip.layout {
        Layout::Classic => {
            // Checked on the NCT6701D too (open question 21).
            let vendor = regs::nct_vendor(io, base)?;
            if vendor != regs::nct::VENDOR {
                return Ok(Err(format!(
                    "its hardware monitor answers with vendor id 0x{vendor:04X}, not 0x5CA3"
                )));
            }
            Ok(Ok(Identity::default()))
        }
        Layout::Ite => {
            let Some(parts) = found.chip.ite else {
                return Err(LpcError::Wrong("ITE chip without its details".into()));
            };
            regs::ite_bank0(io, base, &parts)?;
            let vendor = regs::ite_read(io, base, ite::VENDOR, &parts)?;
            if vendor != 0x90 && vendor != 0x7F {
                return Ok(Err(format!(
                    "its environment controller answers with vendor id 0x{vendor:02X}, not 0x90"
                )));
            }
            if parts.config_bit4 && regs::ite_read(io, base, ite::CONFIG, &parts)? & 0x10 == 0 {
                return Ok(Err(
                    "its environment controller's register 0x00 bit 4 is clear".into(),
                ));
            }
            Ok(Ok(Identity::default()))
        }
        Layout::Ec => {
            let (high, low) = regs::ec_word(io, base, ec::CUSTOMER)?;
            let customer = u16::from(high) << 8 | u16::from(low);
            if !ec::CUSTOMERS.contains(&customer) {
                return Ok(Err(format!(
                    "its firmware has customer id 0x{customer:04X}, which isn't known"
                )));
            }
            let year = regs::ec_read(io, base, ec::BUILD)?;
            let month = regs::ec_read(io, base, ec::BUILD + 1)?;
            let day = regs::ec_read(io, base, ec::BUILD + 2)?;
            let version = regs::ec_word(io, base, ec::VERSION)?;
            Ok(Ok(Identity {
                customer: Some(customer),
                firmware: Some(version),
                built: Some((year, month, day)),
            }))
        }
        Layout::Fintek => Ok(Ok(Identity::default())),
        Layout::ClassicOld | Layout::FintekNamed => {
            Ok(Err("Candela knows this chip by name only".into()))
        }
    }
}

/// Checks only the lock register again (a vendor id that stopped reading, 4.1.1):
/// whether the firmware set the lock again, and clears it when `clear`. Returns
/// whether it was set.
pub(crate) fn relock_check(io: &mut Io<'_>, found: &Found, clear: bool) -> LpcResult<bool> {
    io.key(&NUVOTON_KEY)?;
    let r = (|| {
        io.set_config(0x07, found.chip.device)?;
        let lock = io.config_byte(LOCK_REGISTER)?;
        if lock & LOCK_BIT == 0 {
            return Ok(false);
        }
        if clear {
            io.set_config(LOCK_REGISTER, lock & !LOCK_BIT)?;
        }
        Ok(true)
    })();
    let locked = io.key(&[LEAVE]);
    let set = r?;
    locked?;
    Ok(set)
}

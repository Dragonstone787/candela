//! Register access in the hardware monitor's window (3.3), and turning raw values
//! into readings (4.1 to 4.5).
//!
//! Each access is spelled out as section 6 and the golden packets of section 13
//! have it: a classic Nuvoton register is its bank (0x4E, then the bank), its
//! index and the data port, the bank selected again before every single read
//! (G3, G4); a step that reads or writes several registers of one bank selects it
//! once (G5, G6). ITE registers are the index, its echo (all but the IT8688E) and
//! the data port (G8). EC-layout registers wait for the page port, then page,
//! index, data, and free the page again (G11).

use super::chips::IteParts;
use super::gate::{BANK_REGISTER, ITE_BANK, ITE_BANK_BITS};
use super::lpc::{Engine, Io, LpcError, LpcResult};
use std::time::Duration;

/// Classic Nuvoton map (4.1), addresses as bank << 8 | register.
pub(crate) mod nct {
    pub(crate) const VENDOR_HIGH: u16 = 0x804F;
    pub(crate) const VENDOR_LOW: u16 = 0x004F;
    pub(crate) const VENDOR: u16 = 0x5CA3;
    /// Fan speed registers (RPM, high byte first) of fans 1 to 7.
    pub(crate) const SPEED: [u16; 7] = [0x4C0, 0x4C2, 0x4C4, 0x4C6, 0x4C8, 0x4CA, 0x4CE];
    /// Fan count registers (13 bits) of fans 1 to 7.
    pub(crate) const COUNT: [u16; 7] = [0x4B0, 0x4B2, 0x4B4, 0x4B6, 0x4B8, 0x4BA, 0x4CC];
    /// Mode registers of headers 1 to 7.
    pub(crate) const MODE: [u16; 7] = [0x102, 0x202, 0x302, 0x802, 0x902, 0xA02, 0xB02];
    /// Manual duty registers of headers 1 to 7.
    pub(crate) const DUTY: [u16; 7] = [0x109, 0x209, 0x309, 0x809, 0x909, 0xA09, 0xB09];
    /// The duty each header runs at now. Headers 6 and 7: the manual duty
    /// registers, as Linux reads them on every chip (open question 19).
    pub(crate) const DUTY_NOW: [u16; 7] = [0x001, 0x003, 0x011, 0x013, 0x015, 0xA09, 0xB09];
    /// The mode field (bits 4 to 6) of a mode byte.
    pub(crate) const MODE_FIELD: u8 = 0x70;
    /// Battery monitoring on (bit 0).
    pub(crate) const BATTERY: u16 = 0x05D;
    /// Header 1's output type (bit 0 set: DC).
    pub(crate) const OUTPUT_TYPE: u16 = 0x004;

    /// Voltage inputs: register, mV per count, Linux's usual label.
    pub(crate) const VOLTS: [(u16, f64, &str); 15] = [
        (0x480, 8.0, "CPU core"),
        (0x481, 8.0, ""),
        (0x482, 16.0, "AVSB"),
        (0x483, 16.0, "3VCC"),
        (0x484, 8.0, ""),
        (0x485, 8.0, ""),
        (0x486, 8.0, ""),
        (0x487, 16.0, "3VSB"),
        (0x488, 16.0, "Battery"),
        (0x489, 8.0, "VTT"),
        (0x48A, 8.0, ""),
        (0x48B, 8.0, ""),
        (0x48C, 8.0, ""),
        (0x48D, 8.0, ""),
        (0x48E, 8.0, ""),
    ];
    /// The battery input (in8).
    pub(crate) const BATTERY_INPUT: usize = 8;
    /// NCT6799D only: in15 to in17.
    pub(crate) const EXTRA_VOLTS: [(u16, f64); 3] = [(0x48F, 8.0), (0x470, 16.0), (0x471, 8.0)];

    /// One temperature slot of LHM's NCT6798D / NCT6799D table (4.1.5): value,
    /// half-degree register and bit, select register, direct register.
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct Slot {
        pub value: u16,
        pub half: Option<(u16, u8)>,
        pub select: u16,
    }

    pub(crate) const SLOTS: [Slot; 16] = [
        slot(0x073, Some((0x074, 7)), 0x100),
        slot(0x075, Some((0x076, 7)), 0x200),
        slot(0x077, Some((0x078, 7)), 0x300),
        slot(0x079, Some((0x07A, 7)), 0x800),
        slot(0x07B, Some((0x07C, 7)), 0x900),
        slot(0x07D, Some((0x07E, 7)), 0xA00),
        slot(0x4A0, Some((0x49E, 6)), 0xB00),
        slot(0x027, None, 0x621),
        slot(0x4A2, Some((0x4A1, 7)), 0xC00),
        slot(0x150, Some((0x151, 7)), 0x622),
        slot(0x670, None, 0xC26),
        slot(0x672, None, 0xC27),
        slot(0x674, None, 0xC28),
        slot(0x676, None, 0xC29),
        slot(0x678, None, 0xC2A),
        slot(0x67A, None, 0xC2B),
    ];
    /// The TSENSOR slot: a direct reading on the NCT6701D.
    pub(crate) const TSENSOR_SLOT: usize = 8;

    const fn slot(value: u16, half: Option<(u16, u8)>, select: u16) -> Slot {
        Slot {
            value,
            half,
            select,
        }
    }

    /// Registers that hold one source each, by source code (4.1.5, 4.1.6).
    pub(crate) const DIRECT: [(u16, u8); 19] = [
        (0x490, 1),
        (0x491, 2),
        (0x492, 3),
        (0x493, 4),
        (0x494, 5),
        (0x495, 6),
        (0x496, 10),
        (0x400, 18),
        (0x401, 19),
        (0x402, 20),
        (0x404, 21),
        (0x405, 22),
        (0x406, 23),
        (0x407, 24),
        (0x408, 25),
        (0x419, 26),
        (0x41A, 27),
        (0x4F4, 28),
        (0x4F5, 29),
    ];
    /// The calibrated PECI registers (none on the NCT6796D-S).
    pub(crate) const CALIBRATED: [u16; 2] = [0x4F4, 0x4F5];
    /// The NCT6701D's extra registers, read before its slots: CPU package, the
    /// direct reading at the TSENSOR slot's register, and 0xC2F.
    pub(crate) const NCT6701_EXTRA: [(u16, &str, &str); 3] = [
        (0x409, "cpu_package", "CPU package"),
        (0x4A2, "reg_4a2", "Temperature 0x4A2"),
        (0xC2F, "reg_c2f", "Temperature 0xC2F"),
    ];
}

/// ITE map (4.4).
pub(crate) mod ite {
    pub(crate) const CONFIG: u8 = 0x00;
    pub(crate) const DIVISORS: u8 = 0x0B;
    pub(crate) const COUNTING: u8 = 0x0C;
    pub(crate) const VENDOR: u8 = 0x58;
    /// Fan 1 to 5 count registers, low and high (fan 6 is per chip).
    pub(crate) const COUNTS: [(u8, u8); 5] = [
        (0x0D, 0x18),
        (0x0E, 0x19),
        (0x0F, 0x1A),
        (0x80, 0x81),
        (0x82, 0x83),
    ];
    pub(crate) const VOLTS: [u8; 10] = [0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2F];
    pub(crate) const TEMPS: [u8; 6] = [0x29, 0x2A, 0x2B, 0x2C, 0x2D, 0x2E];
    /// Control byte bit 7: automatic.
    pub(crate) const AUTOMATIC: u8 = 0x80;
    /// Fan control: bit 7 the outputs' polarity, bits 0 to 2 their on/off state.
    pub(crate) const POLARITY: u8 = 0x14;
    /// The IT8613E's pin registers, read with device 0x07 selected (open
    /// question 39).
    pub(crate) const PINS_27: u8 = 0x27;
    pub(crate) const PINS_29: u8 = 0x29;
}

/// EC layout map (4.2), addresses as page << 8 | index.
pub(crate) mod ec {
    pub(crate) const MONITOR: u16 = 0x100;
    pub(crate) const VOLTS: u16 = 0x120;
    pub(crate) const SPEED: u16 = 0x140;
    pub(crate) const DUTY_NOW: u16 = 0x160;
    pub(crate) const FAN_PRESENT: u16 = 0x1C0;
    pub(crate) const OUT_PRESENT: u16 = 0x1D0;
    pub(crate) const CUSTOMER: u16 = 0x602;
    pub(crate) const BUILD: u16 = 0x604;
    pub(crate) const VERSION: u16 = 0x608;
    pub(crate) const MANUAL: u16 = 0xA00;
    /// Customer ids the kernel's driver loads for (section 5), and the ASRock ids
    /// of open question 53 (readings only, as every id but the four MSI ones of
    /// open question 47).
    pub(crate) const CUSTOMERS: [u16; 18] = [
        0x0805, 0x0A0E, 0x0201, 0x0200, 0x0207, 0x020D, 0x162B, 0x0E2C, 0x0E1B, 0x1631, 0x163E,
        0x1621, 0x1633, 0x163D, 0x164A, 0x165F, 0x161F, 0x162C,
    ];
    /// How long the page port may stay busy before Candela frees it anyway.
    pub(crate) const PAGE_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

    // The fan engine (4.2, 4.3, 7.3.3.1).
    /// NCT6687D-R: manual-mode bits of channels 8 to 15, bit n - 8.
    pub(crate) const MANUAL_HIGH: u16 = 0x80F;
    /// Commands of channels 0 to 7, and of channels 10 to 15 (NCT6687D-R).
    pub(crate) const COMMAND: u16 = 0xA28;
    pub(crate) const COMMAND_HIGH: u16 = 0x260;
    /// NCT6687D-R: the duty now of channels 10 to 15, and of channel 9.
    pub(crate) const DUTY_NOW_HIGH: u16 = 0xE00;
    pub(crate) const FAN7_NOW: u16 = 0xC93;
    /// The request register: bit 7 asks for a configuration phase, bit 6 ends it.
    pub(crate) const REQUEST: u16 = 0xA01;
    pub(crate) const REQUEST_BIT: u8 = 0x80;
    pub(crate) const DONE_BIT: u8 = 0x40;
    /// The fan engine's status, read only: bit 3 a configuration phase is open,
    /// bit 4 the last configuration was rejected, bit 5 the check finished, bit 6
    /// the registers are locked.
    pub(crate) const STATUS: u16 = 0xCF8;
    pub(crate) const PHASE: u8 = 0x08;
    pub(crate) const REJECTED: u8 = 0x10;
    pub(crate) const CHECKED: u8 = 0x20;
    pub(crate) const LOCKED: u8 = 0x40;
    /// 7.3.3.1's timing: polls every 1 ms for at most 1 s, 10 ms after the request
    /// and after done, three attempts; a phase found open is watched for 1 s
    /// (open question 50).
    pub(crate) const POLL: std::time::Duration = std::time::Duration::from_millis(1);
    pub(crate) const LIMIT: std::time::Duration = std::time::Duration::from_secs(1);
    pub(crate) const SETTLE: std::time::Duration = std::time::Duration::from_millis(10);
    pub(crate) const ATTEMPTS: u8 = 3;
    pub(crate) const WATCH_OPEN: std::time::Duration = std::time::Duration::from_secs(1);

    /// A phase is open and the registers unlocked (0xCF8 bit 3 set, bit 6 clear).
    pub(crate) fn phase_open(status: u8) -> bool {
        status & PHASE != 0 && status & LOCKED == 0
    }

    /// The manual-mode register of channel `n` and its bit (bit n mod 8).
    pub(crate) fn manual_of(n: u8) -> (u16, u8) {
        if n < 8 {
            (MANUAL, 1 << n)
        } else {
            (MANUAL_HIGH, 1 << (n - 8))
        }
    }

    /// The command register of channel `n`; none for channels 8 and 9 (System
    /// Fan 7's 0x8E9 is never written, section 11).
    pub(crate) fn command_of(n: u8) -> Option<u16> {
        match n {
            0..=7 => Some(COMMAND + u16::from(n)),
            10..=15 => Some(COMMAND_HIGH + u16::from(n - 10)),
            _ => None,
        }
    }

    /// The duty-now register of channel `n` (4.2, 4.3).
    pub(crate) fn now_of(n: u8) -> Option<u16> {
        match n {
            0..=7 => Some(DUTY_NOW + u16::from(n)),
            9 => Some(FAN7_NOW),
            10..=15 => Some(DUTY_NOW_HIGH + u16::from(n - 10)),
            _ => None,
        }
    }

    /// The presence register of channel `n` on `map`, the output's (0x1D0 + n) or
    /// the fan input's (0x1C0 + n): 7.3.3.1 identity point 5. None for a channel
    /// the map has no presence bit for.
    pub(crate) fn presence_of(map: super::super::chips::EcMap, n: u8) -> Option<u16> {
        use super::super::chips::EcMap;
        match (map, n) {
            (EcMap::Plain, 0..=7) | (EcMap::R, 0..=3) => Some(OUT_PRESENT + u16::from(n)),
            (EcMap::R, 9..=15) => Some(FAN_PRESENT + u16::from(n)),
            _ => None,
        }
    }
}

// ---- Nuvoton classic ----

/// Selects a bank: 0x4E to the index port, the bank to the data port.
pub(crate) fn nct_bank(io: &mut Io<'_>, base: u16, bank: u8) -> LpcResult<()> {
    io.outb(base + 5, BANK_REGISTER)?;
    io.outb(base + 6, bank)
}

/// Reads a register of the bank selected in this step.
pub(crate) fn nct_get(io: &mut Io<'_>, base: u16, reg: u8) -> LpcResult<u8> {
    io.outb(base + 5, reg)?;
    io.inb(base + 6)
}

/// Writes a register of the bank selected in this step.
pub(crate) fn nct_put(io: &mut Io<'_>, base: u16, reg: u8, value: u8) -> LpcResult<()> {
    io.outb(base + 5, reg)?;
    io.outb(base + 6, value)
}

/// Reads one register, its bank selected first.
pub(crate) fn nct_read(io: &mut Io<'_>, base: u16, address: u16) -> LpcResult<u8> {
    nct_bank(io, base, (address >> 8) as u8)?;
    nct_get(io, base, address as u8)
}

/// Writes a register of the bank selected in this step, then selects the bank and
/// the register again and reads it back (open question 42). Another value is read
/// once more, so that one wrong read doesn't fail the step.
pub(crate) fn nct_put_checked(
    io: &mut Io<'_>,
    base: u16,
    bank: u8,
    reg: u8,
    value: u8,
) -> LpcResult<()> {
    nct_put(io, base, reg, value)?;
    let mut read = 0;
    for _ in 0..2 {
        nct_bank(io, base, bank)?;
        read = nct_get(io, base, reg)?;
        if read == value {
            return Ok(());
        }
    }
    Err(LpcError::ReadBack {
        register: u16::from(bank) << 8 | u16::from(reg),
        wrote: value,
        read,
    })
}

/// Checks the vendor id (4.1.1, G3).
pub(crate) fn nct_vendor(io: &mut Io<'_>, base: u16) -> LpcResult<u16> {
    let high = nct_read(io, base, nct::VENDOR_HIGH)?;
    let low = nct_read(io, base, nct::VENDOR_LOW)?;
    Ok(u16::from(high) << 8 | u16::from(low))
}

// ---- ITE ----

/// Writes the index and checks its echo; once more if it doesn't match (5).
fn ite_select(io: &mut Io<'_>, base: u16, reg: u8, parts: &IteParts) -> LpcResult<()> {
    io.outb(base + 5, reg)?;
    if !parts.echo {
        return Ok(());
    }
    if io.inb(base + 5)? == reg {
        return Ok(());
    }
    io.outb(base + 5, reg)?;
    if io.inb(base + 5)? == reg {
        Ok(())
    } else {
        Err(LpcError::Echo(reg))
    }
}

/// Makes sure bank 0 is selected: reads 0x06 and writes it back with bits 5 and
/// 6 cleared only when they aren't (3.3).
pub(crate) fn ite_bank0(io: &mut Io<'_>, base: u16, parts: &IteParts) -> LpcResult<()> {
    if !parts.banked {
        return Ok(());
    }
    ite_select(io, base, ITE_BANK, parts)?;
    let bank = io.inb(base + 6)?;
    if bank & ITE_BANK_BITS != 0 {
        ite_select(io, base, ITE_BANK, parts)?;
        io.outb(base + 6, bank & !ITE_BANK_BITS)?;
    }
    Ok(())
}

/// The polarity test of both Linux drivers (4.4, open question 38): register 0x14
/// in bank 0, read only. `false` when bit 7 and bits 0 to 2 all read clear: the
/// firmware left the outputs unconfigured and active low, so every duty would
/// mean its opposite. Returns the byte too, for the note.
pub(crate) fn ite_polarity(io: &mut Io<'_>, base: u16, parts: &IteParts) -> LpcResult<(bool, u8)> {
    ite_bank0(io, base, parts)?;
    let v = ite_read(io, base, ite::POLARITY, parts)?;
    Ok((polarity_ok(v), v))
}

/// Register 0x14's test: bit 7 or one of bits 0 to 2 set.
pub(crate) fn polarity_ok(v: u8) -> bool {
    v & 0x87 != 0
}

pub(crate) fn ite_read(io: &mut Io<'_>, base: u16, reg: u8, parts: &IteParts) -> LpcResult<u8> {
    if parts.bank_every_read {
        ite_bank0(io, base, parts)?;
    }
    ite_select(io, base, reg, parts)?;
    io.inb(base + 6)
}

pub(crate) fn ite_write(
    io: &mut Io<'_>,
    base: u16,
    reg: u8,
    value: u8,
    parts: &IteParts,
) -> LpcResult<()> {
    ite_select(io, base, reg, parts)?;
    io.outb(base + 6, value)
}

/// Writes a register, then selects it again and reads it back (open question 42).
/// Another value is read once more, so that one wrong read doesn't fail the step.
pub(crate) fn ite_write_checked(
    io: &mut Io<'_>,
    base: u16,
    reg: u8,
    value: u8,
    parts: &IteParts,
) -> LpcResult<()> {
    ite_write(io, base, reg, value, parts)?;
    let mut read = 0;
    for _ in 0..2 {
        read = ite_read(io, base, reg, parts)?;
        if read == value {
            return Ok(());
        }
    }
    Err(LpcError::ReadBack {
        register: u16::from(reg),
        wrote: value,
        read,
    })
}

// ---- EC layout ----

/// Reads one EC-layout register (G11).
pub(crate) fn ec_read(io: &mut Io<'_>, base: u16, address: u16) -> LpcResult<u8> {
    let page_port = base + 4;
    let started = io.clock().now();
    loop {
        if io.inb(page_port)? == 0xFF {
            break;
        }
        if io.clock().now().duration_since(started) >= ec::PAGE_WAIT {
            // As LHM: free it anyway (5).
            io.outb(page_port, 0xFF)?;
            break;
        }
        io.sleep(Duration::from_millis(1));
    }
    io.outb(page_port, (address >> 8) as u8)?;
    io.outb(base + 5, address as u8)?;
    let value = io.inb(base + 6);
    io.outb(page_port, 0xFF)?;
    value
}

/// Writes one EC-layout register (W1): as [`ec_read`], with the data port written
/// in place of the read. A page port that stays busy is not freed by force here
/// (section 5 does that for readings only): nothing is written then.
pub(crate) fn ec_write(io: &mut Io<'_>, base: u16, address: u16, value: u8) -> LpcResult<()> {
    let page_port = base + 4;
    let started = io.clock().now();
    while io.inb(page_port)? != 0xFF {
        if io.clock().now().duration_since(started) >= ec::PAGE_WAIT {
            return Err(LpcError::Engine {
                what: Engine::PageBusy,
                written: false,
            });
        }
        io.sleep(Duration::from_millis(1));
    }
    io.outb(page_port, (address >> 8) as u8)?;
    io.outb(base + 5, address as u8)?;
    let written = io.outb(base + 6, value);
    io.outb(page_port, 0xFF)?;
    written
}

pub(crate) fn ec_word(io: &mut Io<'_>, base: u16, address: u16) -> LpcResult<(u8, u8)> {
    Ok((ec_read(io, base, address)?, ec_read(io, base, address + 1)?))
}

// ---- Fintek ----

pub(crate) fn fintek_read(io: &mut Io<'_>, base: u16, reg: u8) -> LpcResult<u8> {
    io.outb(base + 5, reg)?;
    io.inb(base + 6)
}

// ---- Decoding ----

/// A Nuvoton speed register pair: RPM, or `None` when it reads 0xFFFF (then the
/// counts are read instead).
pub(crate) fn nct_speed(high: u8, low: u8) -> Option<u32> {
    let word = u16::from(high) << 8 | u16::from(low);
    (word != 0xFFFF).then_some(u32::from(word))
}

/// A Nuvoton count pair: 0x1FFF or more is a fan standing still, below 0x15 no
/// reading.
pub(crate) fn nct_count(high: u8, low: u8) -> Option<u32> {
    let count = u32::from(high) * 32 + u32::from(low & 0x1F);
    match count {
        0x1FFF.. => Some(0),
        0..0x15 => None,
        _ => Some(1_350_000 / count),
    }
}

/// A slot value: signed whole degrees and a half-degree bit.
pub(crate) fn nct_slot_temp(value: u8, half: bool) -> f64 {
    f64::from(i32::from(value as i8) * 2 + i32::from(half)) / 2.0
}

/// A direct register: signed whole degrees.
pub(crate) fn signed(value: u8) -> f64 {
    f64::from(value as i8)
}

/// NCT6701D direct registers that mean "no reading".
pub(crate) fn nct6701_none(value: u8) -> bool {
    matches!(value, 0x00 | 0xA0 | 0x7E..=0x80)
}

/// An ITE 16-bit count: RPM, 0 for a fan standing still, `None` for no reading.
pub(crate) fn ite_rpm(high: u8, low: u8) -> Option<u32> {
    let count = u32::from(high) << 8 | u32::from(low);
    match count {
        0xFFFF => Some(0),
        0..=0x3F => None,
        _ => Some(1_350_000 / (2 * count)),
    }
}

/// An EC-layout temperature word.
pub(crate) fn ec_temp(high: u8, low: u8) -> f64 {
    signed(high) + if low & 0x80 != 0 { 0.5 } else { 0.0 }
}

/// An EC-layout voltage word, in volts.
pub(crate) fn ec_volts(high: u8, low: u8) -> f64 {
    0.001 * f64::from(16 * u32::from(high) + u32::from(low >> 4))
}

/// An EC-layout speed word (the NCT6687D's 0xFF 0xF8 means standing still).
pub(crate) fn ec_rpm(high: u8, low: u8) -> u32 {
    if (high, low) == (0xFF, 0xF8) {
        0
    } else {
        u32::from(high) << 8 | u32::from(low)
    }
}

/// A Fintek count: 0x0FFF or more is a fan standing still, 0 no reading.
pub(crate) fn fintek_rpm(high: u8, low: u8) -> Option<u32> {
    let count = u32::from(high) << 8 | u32::from(low);
    match count {
        0 => None,
        0x0FFF.. => Some(0),
        _ => Some(1_500_000 / count),
    }
}

/// The duty byte for a percentage: round(percent × 255 / 100) (7.4). Not a
/// number is full speed.
pub(crate) fn duty_byte(percent: f32) -> u8 {
    if percent.is_nan() {
        return 0xFF;
    }
    (f64::from(percent.clamp(0.0, 100.0)) * 255.0 / 100.0).round() as u8
}

/// The percentage a duty byte stands for.
pub(crate) fn duty_percent(byte: u8) -> f32 {
    (f32::from(byte) * 100.0 / 255.0 * 10.0).round() / 10.0
}

/// The lowest duty byte that is at least `percent` (a pump's floor).
pub(crate) fn floor_byte(percent: f32) -> u8 {
    (f64::from(percent.clamp(0.0, 100.0)) * 255.0 / 100.0).ceil() as u8
}

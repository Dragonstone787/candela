//! The allow-list. Every write this driver makes passes one check right before it
//! goes out, and whatever the check doesn't know is refused:
//!
//! - **Windows (PawnIO):** [`Gate::config`] for each `superio_outb` and
//!   [`Gate::port`] for each `pio_outb`, both in [`super::lpc::Io`], the only place
//!   that calls those two functions. They let through, per chip family:
//!   - at the slot's index port, the unlock and lock keys of section 3.2 and
//!     nothing else, never at a second ITE chip found unlocked, never at the IT8883
//!     bridge, and the ITE key at 0x4E only to a chip whose id read 0xFFFF without
//!     a key (3.2);
//!   - in configuration space, register 0x07 with the chip's hardware-monitor
//!     device (and the classic Nuvoton pin device 0x12, and the IT8613E's GPIO
//!     device 0x07, to read their pins); the ITE lock (0x02 ← 0x02) at 0x2E only
//!     after the ITE key, and at 0x4E only after Candela's own ITE key there when
//!     the id read after it is none of the second chips', the bridge's or 0xFFFF
//!     (the lead's decision on open question 44); and, by the project
//!     lead's decision on open question 2, bit 4 of register 0x28 of the Nuvoton
//!     hardware monitor cleared by a read-modify-write of the value just read, on
//!     classic chips from the NCT6791D on, only while it reads set;
//!   - in the hardware monitor's window: index writes (a selection only); on
//!     classic Nuvoton chips the bank register 0x4E with a bank the map uses; on
//!     banked ITE chips 0x06 with bits 5 and 6 cleared from the value just read;
//!     on the EC layout the page port with a page the map reads or 0xFF; and the
//!     mode and duty registers of a header the user handed over ([`Armed`]), with
//!     the values of sections 7.3 to 7.5 only: the saved byte, the manual form of
//!     the mode or control byte worked out at the take-over, a duty at or above
//!     the header's lowest (or the saved one), and for ITE outputs 1 to 3 their
//!     own bit of 0x13 flipped from the value just read, on the chips whose 0x13
//!     Candela sets ([`MainBits::Set`]). Never: register 0x13 on the other ITE
//!     chips, the IT8613E's outputs 1, 4 and 5 (control 0x15, 0x7F, 0x1E, 0x1F,
//!     duty 0x63, 0x7B, 0xA3), any header register of a chip that failed the
//!     polarity test ([`Writes::None`]), and on the Gigabyte chips of open
//!     question 41 anything but the saved bytes ([`Writes::RestoreOnly`]).
//!   - on the EC layout, only on a board whose identity gave a map (open question
//!     47, [`Gate::set_ec_map`]) and only the writes of 7.3.3.1 (section 11):
//!     0xA01 with bit 7 set by a read-modify-write of the value just read, only
//!     while the last 0xCF8 read showed no phase open and at most three times in
//!     one hold; 0xA01 with bit 6 set the same way, only inside an open phase; and
//!     inside an open phase (the last 0xCF8 read: bit 3 set, bit 6 clear) one
//!     command of one channel the user handed over ([`Armed::Ec`]), at or above its
//!     lowest or its saved byte, then that channel's manual-mode register with only
//!     its own bit different from the value just read, set or as saved. A command
//!     below the lowest (the saved byte) must be followed by the saved bit before
//!     done goes out. A channel is armed only after its presence bit read set in
//!     the same hold, and only one of the map's ([`EcMap::drives`]). Never 0xCF8,
//!     page 4, the curves, the monitoring and voltage-source registers, or 0xA01
//!     cleared or as a whole byte.
//! - **Linux (hwmon):** [`FileGate::check`] for each file write in
//!   [`super::sysfs`]: `pwmN` and `pwmN_enable` of a handed-over header in the
//!   chip's own folder, `pwmN_enable` only 1 or the value read before Candela's
//!   first change (never 0), `pwmN` at or above the header's lowest or its saved
//!   value.
//!
//! Section 11 lists what must never go out; the tests try every register and port
//! value and show that only the above gets through.

use super::chips::{Chip, EcMap, ITE_DUTY, Layout, MainBits};
use super::regs::ec;
use std::path::{Path, PathBuf};

/// The Nuvoton and Fintek key (3.2).
pub(crate) const NUVOTON_KEY: [u8; 2] = [0x87, 0x87];
/// The ITE key at 0x2E.
pub(crate) const ITE_KEY_2E: [u8; 4] = [0x87, 0x01, 0x55, 0x55];
/// The ITE key at 0x4E.
pub(crate) const ITE_KEY_4E: [u8; 4] = [0x87, 0x01, 0x55, 0xAA];
/// Locks a Nuvoton or Fintek chip again.
pub(crate) const LEAVE: u8 = 0xAA;
/// The classic Nuvoton bank register.
pub(crate) const BANK_REGISTER: u8 = 0x4E;
/// Banks the classic map reads or writes (4.1).
pub(crate) const BANKS: [u8; 12] = [
    0x00, 0x01, 0x02, 0x03, 0x04, 0x06, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x80,
];
/// Pages the EC layout uses (4.2, 4.3, open question 52): 0x01 the readings,
/// 0x02 the commands of channels 10 to 15, 0x06 the identity, 0x08 0x80F, 0x0A
/// 0xA00, 0xA01 and the commands of channels 0 to 7, 0x0C 0xCF8 and System Fan 7's
/// duty now, 0x0E the duty now of channels 10 to 15. Never page 0x04 (the
/// firmware's SMBus controller, section 11), nor the curves' 0x09 and 0x0B.
pub(crate) const EC_PAGES: [u8; 7] = [0x01, 0x02, 0x06, 0x08, 0x0A, 0x0C, 0x0E];
/// The ITE bank register and its bank bits.
pub(crate) const ITE_BANK: u8 = 0x06;
pub(crate) const ITE_BANK_BITS: u8 = 0x60;
/// The ITE fan main control register.
pub(crate) const ITE_MAIN: u8 = 0x13;
/// The Nuvoton lock register and bit.
pub(crate) const LOCK_REGISTER: u8 = 0x28;
pub(crate) const LOCK_BIT: u8 = 0x10;
/// The classic Nuvoton pin-configuration device.
pub(crate) const PIN_DEVICE: u8 = 0x12;
/// The ITE GPIO device, selected to read the IT8613E's pins (open question 39).
pub(crate) const ITE_GPIO_DEVICE: u8 = 0x07;
/// The ITE ids after Candela's own key at 0x4E that keep the chip in
/// configuration mode: the second chips, the bridge, nothing (open question 44).
pub(crate) const STAY_AT_4E: [u16; 5] = [0x8790, 0x8733, 0x8695, 0x8883, 0xFFFF];
/// The IT8613E's control registers of outputs 4 and 5 in both Linux drivers,
/// which no output of Candela's may reach (section 11).
const IT8613_OTHER_CONTROL: [u8; 2] = [0x1E, 0x1F];

/// What the header registers of one chip may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Writes {
    /// What an armed header's step writes (sections 7.3 to 7.5).
    All,
    /// Only the saved bytes, to hand back what an older version took (the
    /// Gigabyte chips of open question 41).
    RestoreOnly,
    /// Nothing: the chip failed the ITE polarity test (open question 38).
    None,
}

/// A header the user handed over: the registers it may write, and with what.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Armed {
    /// Nuvoton classic: the mode and manual duty registers (bank << 8 | register).
    Nuvoton {
        header: u8,
        mode: u16,
        duty: u16,
        /// The mode byte with bits 4 to 7 cleared (7.3.1 step 4).
        manual: u8,
        saved_mode: u8,
        saved_duty: u8,
        lowest: u8,
    },
    /// ITE: the control and duty registers, and for outputs 1 to 3 the bit of 0x13.
    Ite {
        header: u8,
        control: u8,
        duty: u8,
        /// The saved control byte with bit 7 cleared (7.3.2 step 5).
        manual: u8,
        saved_control: u8,
        saved_duty: u8,
        lowest: u8,
        main_bit: Option<u8>,
    },
    /// EC layout: one channel's command and manual bit (7.3.3.1). Armed only
    /// through [`Gate::arm_ec`].
    Ec {
        /// The channel, from 0; its header is channel + 1.
        channel: u8,
        saved_manual: bool,
        saved_command: u8,
        lowest: u8,
    },
}

impl Armed {
    fn header(&self) -> u8 {
        match *self {
            Armed::Nuvoton { header, .. } | Armed::Ite { header, .. } => header,
            Armed::Ec { channel, .. } => channel + 1,
        }
    }
}

fn refused(what: String, why: &str) -> String {
    format!("refused to write {what}: {why}")
}

/// What may be written to one port pair, given what was read and written before.
#[derive(Clone, Debug)]
pub(crate) struct Gate {
    slot: u8,
    index_port: u16,
    data_port: u16,
    /// The chip, once identified.
    chip: Option<Chip>,
    /// The chip was found unlocked (a second ITE chip): no key, no lock.
    found_unlocked: bool,
    /// The IT8883 bridge answered: nothing goes to this slot.
    bridge: bool,
    /// The hardware monitor's window, once found.
    base: Option<u16>,
    /// Windows and the project lead's decision: the lock bit may be cleared.
    may_clear_lock: bool,
    writes: Writes,
    armed: Vec<Armed>,
    // What this hold has seen; another program may change any of it between holds.
    key: Vec<u8>,
    keyed: bool,
    keyless: Option<u16>,
    /// The id word read at 0x20 after a key in this hold.
    keyed_id: Option<u16>,
    ite_entered: bool,
    device: Option<u8>,
    lock_read: Option<u8>,
    index: Option<u8>,
    bank: Option<u8>,
    last_bank: Option<u8>,
    last_main: Option<u8>,
    /// EC layout: the map the board's identity gave; none: no data write at all.
    ec_map: Option<EcMap>,
    /// EC, this hold: the page selected (none after 0xFF).
    page: Option<u8>,
    /// EC, this hold: the last data access, if it was a read (address, value).
    ec_last: Option<(u16, u8)>,
    /// EC, this hold: 0xCF8 as last read.
    ec_status: Option<u8>,
    /// EC, this hold: requests sent.
    ec_requests: u8,
    /// EC, this hold: the channel whose command went out in the phase open now,
    /// and whether that command was below its lowest (the saved byte).
    ec_channel: Option<(u8, bool)>,
    /// EC, this hold: the saved bit went back after a command below the lowest.
    ec_restored: bool,
    /// EC, this hold: the manual-mode register went out in the phase open now.
    ec_manual: bool,
    /// EC, this hold: channels whose presence bit read set.
    ec_present: Vec<u8>,
}

impl Gate {
    pub(crate) fn new(slot: u8) -> Self {
        let index_port = if slot == 0 { 0x2E } else { 0x4E };
        Self {
            slot,
            index_port,
            data_port: index_port + 1,
            chip: None,
            found_unlocked: false,
            bridge: false,
            base: None,
            may_clear_lock: false,
            writes: Writes::All,
            armed: Vec::new(),
            key: Vec::new(),
            keyed: false,
            keyless: None,
            keyed_id: None,
            ite_entered: false,
            device: None,
            lock_read: None,
            index: None,
            bank: None,
            last_bank: None,
            last_main: None,
            ec_map: None,
            page: None,
            ec_last: None,
            ec_status: None,
            ec_requests: 0,
            ec_channel: None,
            ec_restored: false,
            ec_manual: false,
            ec_present: Vec::new(),
        }
    }

    pub(crate) fn index_port(&self) -> u16 {
        self.index_port
    }

    /// A new mutex hold: forget what the chip's selections were.
    pub(crate) fn begin_hold(&mut self) {
        self.key.clear();
        self.keyed = false;
        self.keyed_id = None;
        self.ite_entered = false;
        self.device = None;
        self.lock_read = None;
        self.index = None;
        self.bank = None;
        self.last_bank = None;
        self.last_main = None;
        self.page = None;
        self.ec_last = None;
        self.ec_status = None;
        self.ec_requests = 0;
        self.ec_channel = None;
        self.ec_restored = false;
        self.ec_manual = false;
        self.ec_present.clear();
    }

    /// Detection starts afresh (7.1 runs again after a resume).
    pub(crate) fn forget_chip(&mut self) {
        self.chip = None;
        self.found_unlocked = false;
        self.bridge = false;
        self.base = None;
        self.keyless = None;
        self.writes = Writes::All;
        self.armed.clear();
        self.ec_map = None;
    }

    /// EC layout: the map the identity of 7.3.3.1 gave this board, or none (then
    /// nothing but selections goes to the chip).
    pub(crate) fn set_ec_map(&mut self, map: Option<EcMap>) {
        self.ec_map = map;
        if map.is_none() {
            self.armed.retain(|a| !matches!(a, Armed::Ec { .. }));
        }
    }

    pub(crate) fn identify(&mut self, chip: Chip, found_unlocked: bool) {
        self.chip = Some(chip);
        self.found_unlocked = found_unlocked;
    }

    pub(crate) fn set_bridge(&mut self) {
        self.bridge = true;
    }

    pub(crate) fn set_window(&mut self, base: u16) {
        self.base = Some(base);
    }

    pub(crate) fn allow_lock_clearing(&mut self, allow: bool) {
        self.may_clear_lock = allow;
    }

    /// What this chip's header registers may take from now on (until the chip is
    /// detected again).
    pub(crate) fn set_writes(&mut self, writes: Writes) {
        self.writes = writes;
    }

    /// Lets the header's registers be written. Called after its saved bytes are on
    /// disk (7.3 step 3). EC channels arm through [`Gate::arm_ec`] only.
    pub(crate) fn arm(&mut self, armed: Armed) {
        if matches!(armed, Armed::Ec { .. }) {
            return;
        }
        self.armed.retain(|a| a.header() != armed.header());
        self.armed.push(armed);
    }

    /// Lets an EC channel's command and manual bit be written (7.3.3.1): only on a
    /// board whose identity gave a map, a channel that map drives, whose presence
    /// bit read set in this hold. Called after its saved bytes are on disk.
    pub(crate) fn arm_ec(&mut self, armed: Armed) -> Result<(), String> {
        let Armed::Ec { channel, .. } = armed else {
            return Err("not an EC channel".into());
        };
        let Some(map) = self.ec_map else {
            return Err(refused(
                format!("channel {channel}"),
                "this board isn't one whose fan engine Candela writes (open question 47)",
            ));
        };
        if !map.drives(channel) {
            return Err(refused(
                format!("channel {channel}"),
                "Candela doesn't drive this channel on this board (section 11)",
            ));
        }
        if !self.ec_present.contains(&channel) {
            return Err(refused(
                format!("channel {channel}"),
                "its presence bit wasn't read set in this step",
            ));
        }
        self.armed.retain(|a| a.header() != armed.header());
        self.armed.push(armed);
        Ok(())
    }

    pub(crate) fn disarm(&mut self, header: u8) {
        self.armed.retain(|a| a.header() != header);
    }

    pub(crate) fn any_armed(&self) -> bool {
        !self.armed.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn is_armed(&self, header: u8) -> bool {
        self.armed.iter().any(|a| a.header() == header)
    }

    pub(crate) fn armed(&self, header: u8) -> Option<Armed> {
        self.armed.iter().copied().find(|a| a.header() == header)
    }

    /// `superio_inw` read `word` at `reg`.
    pub(crate) fn saw_config_word(&mut self, reg: u8, word: u16) {
        if reg == 0x20 {
            if self.keyed {
                self.keyed_id = Some(word);
            } else {
                self.keyless = Some(word);
            }
        }
    }

    /// The ITE lock (0x02 ← 0x02) may go out now: after the ITE key in this hold,
    /// at 0x2E always, at 0x4E only when the id read after the key keeps no chip
    /// in configuration mode (open question 44).
    fn ite_leave_allowed(&self) -> bool {
        self.ite_entered
            && !self.found_unlocked
            && (self.slot == 0 || self.keyed_id.is_some_and(|id| !STAY_AT_4E.contains(&id)))
    }

    /// `superio_inb` read `value` at `reg`.
    pub(crate) fn saw_config_byte(&mut self, reg: u8, value: u8) {
        if reg == LOCK_REGISTER && self.device == Some(0x0B) {
            self.lock_read = Some(value);
        }
    }

    /// `pio_inb` read `value` at `port`.
    pub(crate) fn saw_port(&mut self, port: u16, value: u8) {
        let (Some(base), Some(chip)) = (self.base, self.chip) else {
            return;
        };
        if chip.layout == Layout::Ec && port == base + 6 {
            let Some(address) = self.ec_address() else {
                return;
            };
            self.ec_last = Some((address, value));
            if address == ec::STATUS {
                self.ec_status = Some(value);
                if !ec::phase_open(value) {
                    // The phase is over (or was lost): its channel is forgotten.
                    self.ec_channel = None;
                    self.ec_restored = false;
                    self.ec_manual = false;
                }
            }
            if value & 0x80 != 0
                && let Some(map) = self.ec_map
                && let Some(channel) =
                    (0..16u8).find(|&n| ec::presence_of(map, n) == Some(address))
                && !self.ec_present.contains(&channel)
            {
                self.ec_present.push(channel);
            }
        }
        if chip.layout == Layout::Ite && port == base + 6 {
            match self.index {
                Some(ITE_BANK) => self.last_bank = Some(value),
                Some(ITE_MAIN) => self.last_main = Some(value),
                _ => {}
            }
        }
    }

    /// `find_bars` changed the device selection.
    pub(crate) fn saw_find_bars(&mut self) {
        self.device = None;
    }

    /// Checks `superio_outb [reg, value]`.
    pub(crate) fn config(&mut self, reg: u8, value: u8) -> Result<(), String> {
        let what = || format!("configuration register 0x{reg:02X} with 0x{value:02X}");
        if self.bridge {
            return Err(refused(what(), "the IT8883 bridge answered at this slot"));
        }
        let Some(chip) = self.chip else {
            // Before a chip is known only the ITE lock after the ITE key can go out.
            if reg == 0x02 && value == 0x02 && self.ite_leave_allowed() {
                self.ite_entered = false;
                return Ok(());
            }
            return Err(refused(what(), "no chip is identified at this slot"));
        };
        match reg {
            0x07 => {
                let pins = (chip.layout == Layout::Classic && value == PIN_DEVICE)
                    || (chip.ite.is_some_and(|p| p.gpio_pins) && value == ITE_GPIO_DEVICE);
                if value == chip.device || pins {
                    self.device = Some(value);
                    self.lock_read = None;
                    Ok(())
                } else {
                    Err(refused(
                        what(),
                        "only the hardware monitor's device is selected",
                    ))
                }
            }
            LOCK_REGISTER => {
                let read = self.lock_read.filter(|v| v & LOCK_BIT != 0);
                let allowed = self.may_clear_lock
                    && chip.layout == Layout::Classic
                    && chip.lock_bit
                    && !self.found_unlocked
                    && self.device == Some(0x0B)
                    && read.is_some_and(|r| value == r & !LOCK_BIT);
                if allowed {
                    self.lock_read = None;
                    Ok(())
                } else {
                    Err(refused(
                        what(),
                        "only bit 4, read set just before, is cleared, on classic chips from the NCT6791D on",
                    ))
                }
            }
            0x02 if value == 0x02 && self.ite_leave_allowed() => {
                self.ite_entered = false;
                Ok(())
            }
            _ => Err(refused(what(), "not on the allow-list (section 11)")),
        }
    }

    /// Checks `pio_outb [port, value]`.
    pub(crate) fn port(&mut self, port: u16, value: u8) -> Result<(), String> {
        let what = || format!("port 0x{port:03X} with 0x{value:02X}");
        if self.bridge {
            return Err(refused(what(), "the IT8883 bridge answered at this slot"));
        }
        if port == self.index_port {
            return self.key_byte(value).map_err(|why| refused(what(), why));
        }
        if port == self.data_port {
            return Err(refused(
                what(),
                "configuration data goes through superio_outb",
            ));
        }
        let (Some(base), Some(chip)) = (self.base, self.chip) else {
            return Err(refused(what(), "no hardware-monitor window is known"));
        };
        if !(base..=base + 7).contains(&port) {
            return Err(refused(what(), "outside the hardware monitor's window"));
        }
        let offset = port - base;
        let result = match (chip.layout, offset) {
            (Layout::Classic | Layout::Ite | Layout::Ec | Layout::Fintek, 5) => {
                self.index = Some(value);
                Ok(())
            }
            (Layout::Classic, 6) => self.nuvoton_data(value),
            (Layout::Ite, 6) => self.ite_data(chip, value),
            (Layout::Ec, 4) if value == 0xFF => {
                self.page = None;
                Ok(())
            }
            (Layout::Ec, 4) if EC_PAGES.contains(&value) => {
                self.page = Some(value);
                Ok(())
            }
            (Layout::Ec, 6) => self.ec_data(value),
            _ => Err("not on the allow-list (section 11)"),
        };
        result.map_err(|why| refused(what(), why))
    }

    /// The EC register the page and index of this hold select.
    fn ec_address(&self) -> Option<u16> {
        Some(u16::from(self.page?) << 8 | u16::from(self.index?))
    }

    /// An EC data write: 7.3.3.1's writes, nothing else (section 11).
    fn ec_data(&mut self, value: u8) -> Result<(), &'static str> {
        let Some(address) = self.ec_address() else {
            return Err("no page and register selected in this hold");
        };
        // A write ends "the value just read".
        let last = self.ec_last.take();
        if self.ec_map.is_none() {
            return Err("this board isn't one whose fan engine Candela writes (open question 47)");
        }
        if self.writes != Writes::All {
            return Err("nothing is written to this chip's headers");
        }
        let armed: Vec<(u8, bool, u8, u8)> = self
            .armed
            .iter()
            .filter_map(|a| match *a {
                Armed::Ec {
                    channel,
                    saved_manual,
                    saved_command,
                    lowest,
                } => Some((channel, saved_manual, saved_command, lowest)),
                _ => None,
            })
            .collect();
        if armed.is_empty() {
            return Err("no channel of this chip is handed over");
        }
        let open = self.ec_status.is_some_and(ec::phase_open);
        if address == ec::REQUEST {
            let Some((ec::REQUEST, read)) = last else {
                return Err("0xA01 only from the value just read");
            };
            if value == read | ec::REQUEST_BIT && read & ec::REQUEST_BIT == 0 {
                if !self.ec_status.is_some_and(|s| s & ec::PHASE == 0) {
                    return Err("a request only while no configuration phase is open");
                }
                if self.ec_requests >= ec::ATTEMPTS {
                    return Err("at most three requests in one step");
                }
                self.ec_requests += 1;
                self.ec_channel = None;
                self.ec_restored = false;
                self.ec_manual = false;
                return Ok(());
            }
            if value == read | ec::DONE_BIT {
                if !open {
                    return Err("done only inside an open configuration phase");
                }
                if self.ec_channel.is_none() {
                    return Err("done only after this phase's command");
                }
                if self.ec_channel.is_some_and(|(_, low)| low) && !self.ec_restored {
                    return Err("a command below the lowest goes only with the saved bit");
                }
                self.ec_channel = None;
                self.ec_restored = false;
                self.ec_manual = false;
                // The status must be read again before anything more goes out.
                self.ec_status = None;
                return Ok(());
            }
            return Err("0xA01 takes only bit 7 or bit 6 set, every other bit as read");
        }
        for (channel, saved_manual, saved_command, lowest) in armed {
            let (manual_reg, bit) = ec::manual_of(channel);
            if ec::command_of(channel) == Some(address) {
                if !open {
                    return Err("a command only inside an open configuration phase");
                }
                if self.ec_channel.is_some() {
                    return Err("one command per configuration phase");
                }
                if value < lowest && value != saved_command {
                    return Err("a duty below the header's lowest");
                }
                self.ec_channel = Some((channel, value < lowest));
                self.ec_restored = false;
                return Ok(());
            }
            if address == manual_reg && self.ec_channel.is_some_and(|(c, _)| c == channel) {
                if !open {
                    return Err("the manual bit only inside an open configuration phase");
                }
                if self.ec_manual {
                    return Err("one write of the manual-mode register per configuration phase");
                }
                let Some((_, read)) = last.filter(|(a, _)| *a == manual_reg) else {
                    return Err("the manual-mode register only from the value just read");
                };
                if (value ^ read) & !bit != 0 {
                    return Err("another bit of the manual-mode register");
                }
                let set = value & bit != 0;
                if !set && set != saved_manual {
                    return Err("the manual bit only set, or as saved");
                }
                let low = self.ec_channel.is_some_and(|(_, low)| low);
                if low && set != saved_manual {
                    return Err("a command below the lowest goes only with the saved bit");
                }
                self.ec_restored = set == saved_manual;
                self.ec_manual = true;
                return Ok(());
            }
        }
        Err("not the command or manual bit of a channel the user handed over (section 11)")
    }

    fn key_byte(&mut self, value: u8) -> Result<(), &'static str> {
        if self.found_unlocked {
            return Err("this chip was found unlocked: no key and no lock");
        }
        let ite_key: &[u8] = if self.slot == 0 {
            &ITE_KEY_2E
        } else if self.keyless == Some(0xFFFF) {
            &ITE_KEY_4E
        } else {
            // 3.2: never the ITE key at 0x4E unless the chip read 0xFFFF keyless.
            &[]
        };
        let leave: &[u8] = &[LEAVE];
        let sequences: [&[u8]; 3] = [&NUVOTON_KEY, ite_key, leave];
        let mut candidate = self.key.clone();
        candidate.push(value);
        if let Some(done) = sequences
            .iter()
            .find(|s| !s.is_empty() && **s == candidate.as_slice())
        {
            self.ite_entered = *done == ite_key;
            self.key.clear();
            self.keyed = true;
            return Ok(());
        }
        if sequences
            .iter()
            .any(|s| s.len() > candidate.len() && s.starts_with(&candidate))
        {
            self.key = candidate;
            self.keyed = true;
            return Ok(());
        }
        Err("not a key or lock byte of section 3.2 in this order")
    }

    fn nuvoton_data(&mut self, value: u8) -> Result<(), &'static str> {
        let Some(index) = self.index else {
            return Err("no register selected in this hold");
        };
        if index == BANK_REGISTER {
            return if BANKS.contains(&value) {
                self.bank = Some(value);
                Ok(())
            } else {
                Err("not a bank the map uses")
            };
        }
        let Some(bank) = self.bank else {
            return Err("no bank selected in this hold");
        };
        let address = u16::from(bank) << 8 | u16::from(index);
        for a in &self.armed {
            if let Armed::Nuvoton {
                mode,
                duty,
                manual,
                saved_mode,
                saved_duty,
                lowest,
                ..
            } = *a
            {
                if address == mode {
                    return match self.writes {
                        Writes::None => Err(NO_WRITES),
                        Writes::RestoreOnly if value == saved_mode => Ok(()),
                        Writes::RestoreOnly => Err(RESTORE_ONLY),
                        Writes::All if value == manual || value == saved_mode => Ok(()),
                        Writes::All => {
                            Err("a mode byte other than the saved one or its manual form")
                        }
                    };
                }
                if address == duty {
                    return match self.writes {
                        Writes::None => Err(NO_WRITES),
                        Writes::RestoreOnly if value == saved_duty => Ok(()),
                        Writes::RestoreOnly => Err(RESTORE_ONLY),
                        Writes::All if value >= lowest || value == saved_duty => Ok(()),
                        Writes::All => Err("a duty below the header's lowest"),
                    };
                }
            }
        }
        Err("not the mode or duty register of a header the user handed over")
    }

    fn ite_data(&mut self, chip: Chip, value: u8) -> Result<(), &'static str> {
        let Some(index) = self.index else {
            return Err("no register selected in this hold");
        };
        let banked = chip.ite.is_some_and(|p| p.banked);
        if index == ITE_BANK && banked {
            let ok = self
                .last_bank
                .is_some_and(|b| b & ITE_BANK_BITS != 0 && value == b & !ITE_BANK_BITS);
            return if ok {
                self.last_bank = None;
                Ok(())
            } else {
                Err("only bank 0, from the value just read")
            };
        }
        if let Some(why) = ite_forbidden(&chip, index) {
            return Err(why);
        }
        for a in &self.armed {
            if let Armed::Ite {
                control,
                duty,
                manual,
                saved_control,
                saved_duty,
                lowest,
                main_bit,
                ..
            } = *a
            {
                if index == control {
                    return match self.writes {
                        Writes::None => Err(NO_WRITES),
                        Writes::RestoreOnly if value == saved_control => Ok(()),
                        Writes::RestoreOnly => Err(RESTORE_ONLY),
                        Writes::All if value == manual || value == saved_control => Ok(()),
                        Writes::All => {
                            Err("a control byte other than the saved one or its manual form")
                        }
                    };
                }
                if index == duty {
                    return match self.writes {
                        Writes::None => Err(NO_WRITES),
                        Writes::RestoreOnly if value == saved_duty => Ok(()),
                        Writes::RestoreOnly => Err(RESTORE_ONLY),
                        Writes::All if value >= lowest || value == saved_duty => Ok(()),
                        Writes::All => Err("a duty below the header's lowest"),
                    };
                }
                if index == ITE_MAIN
                    && self.writes == Writes::All
                    && let (Some(bit), Some(read)) = (main_bit, self.last_main)
                    && value ^ read == 1 << bit
                {
                    self.last_main = Some(value);
                    return Ok(());
                }
            }
        }
        Err("not a register of a header the user handed over")
    }
}

const NO_WRITES: &str = "this chip failed the polarity test (register 0x14): nothing is written to its headers";
const RESTORE_ONLY: &str =
    "only the saved bytes go to this chip's headers (manual control isn't confirmed on it)";

/// ITE registers no header of `chip` may write, whatever is armed (section 11):
/// 0x13 on the chips whose on/off bits Candela leaves alone, and the control and
/// duty registers of the outputs Candela doesn't drive (the IT8613E's 1, 4 and 5,
/// with the control registers both Linux drivers give its outputs 4 and 5).
fn ite_forbidden(chip: &Chip, index: u8) -> Option<&'static str> {
    let parts = chip.ite?;
    if index == ITE_MAIN && parts.main != MainBits::Set {
        return Some("register 0x13 is never written on this chip");
    }
    let undriven = (0..6usize).filter(|i| parts.drive_mask >> i & 1 == 0);
    let mut registers = undriven.flat_map(|i| [parts.control[i], ITE_DUTY[i]]);
    if registers.any(|r| r == index)
        || (parts.drive_mask != 0x3F && IT8613_OTHER_CONTROL.contains(&index))
    {
        return Some("an output Candela doesn't drive on this chip");
    }
    None
}

/// A header handed over on Linux: its saved values and lowest duty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FileArmed {
    pub header: u8,
    pub saved_enable: i64,
    pub saved_pwm: u8,
    pub lowest: u8,
}

/// What may be written in one hwmon folder.
#[derive(Clone, Debug)]
pub(crate) struct FileGate {
    dir: PathBuf,
    armed: Vec<FileArmed>,
}

impl FileGate {
    pub(crate) fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            armed: Vec::new(),
        }
    }

    pub(crate) fn arm(&mut self, armed: FileArmed) {
        self.armed.retain(|a| a.header != armed.header);
        self.armed.push(armed);
    }

    pub(crate) fn disarm(&mut self, header: u8) {
        self.armed.retain(|a| a.header != header);
    }

    /// Checks writing `value` to `path`.
    pub(crate) fn check(&self, path: &Path, value: &str) -> Result<(), String> {
        let what = || format!("{} with {value:?}", path.display());
        if path.parent() != Some(self.dir.as_path()) {
            return Err(refused(what(), "not in the chip's own hwmon folder"));
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        for a in &self.armed {
            if name == format!("pwm{}_enable", a.header) {
                let v: Option<i64> = value.trim().parse().ok();
                return match v {
                    Some(0) => Err(refused(what(), "pwmN_enable is never 0 (section 11)")),
                    Some(v) if v == 1 || v == a.saved_enable => Ok(()),
                    _ => Err(refused(what(), "only 1 or the value read before")),
                };
            }
            if name == format!("pwm{}", a.header) {
                let v: Option<u8> = value.trim().parse().ok();
                return match v {
                    Some(v) if v >= a.lowest || v == a.saved_pwm => Ok(()),
                    _ => Err(refused(what(), "a duty below the header's lowest")),
                };
            }
        }
        Err(refused(
            what(),
            "only pwmN and pwmN_enable of a header the user handed over",
        ))
    }
}

//! The Kraken headsets that don't speak the 90-byte report (`docs/protocols/razer-2.md`,
//! the section numbers below are that file's): the older Krakens in the memory
//! format and the Kraken V4 family and Barracuda X Chroma in the V4 format. The Kraken V3 family, the
//! headset behind `1532:0560` among it (section 16.3), is not opened (sections 2.4
//! and 11), and never gets the memory format's writes, not even through a device
//! rule that opens it as an older Kraken ([`V3_IDS`]).
//!
//! # Memory format (sections 4.2, 6.3, 7.3)
//!
//! A 37-byte output report with report id 04 reads or writes the headset's memory:
//! what to do (00 read working memory, 20 read EEPROM, 40 write working memory),
//! a byte count, a big-endian address and up to 32 data bytes. A read is answered
//! by the next input report 05 (33 bytes). No checksum, no transaction id, no
//! status. What Candela sends ([`allowed_memory`] lets nothing else out):
//!
//! | Request | Meaning |
//! |---|---|
//! | `04 40 03 11 89 rr gg bb` (or 4 bytes with intensity) | the live colour |
//! | `04 40 01 hh ll ee` | the effect byte at the model's address: 00 off, 01 static (show the live colour); at stop the byte read at start |
//! | `04 00 01 hh ll`, `04 00 04 11 89` | read the effect byte and the live colour |
//! | `04 20 02 00 30`, `04 20 16 7F 00` | read the firmware version and the serial number |
//!
//! Whether the headset copies working-memory writes to its EEPROM is open
//! (question 16), so it only gets lighting that stands still
//! ([`OutputMode::Still`](candela_core::OutputMode::Still)): Candela writes only when
//! the colour changed, at most once a second, and waits 15 ms per byte after the writes at stop. The classic
//! Kraken 7.1 has no colour: its logo is on (effect 01) for any colour but black.
//!
//! # V4 format (sections 4.3, 6.4, 7.4)
//!
//! A 64-byte output report with report id 02 carrying the 90-byte report's class
//! and id: status 00, transaction id 0x60, packet count 0000, protocol type 00,
//! data size, class, id, a wireless flag (00 on the cable ids, 80 on the receiver
//! ids), 52 argument bytes, a checksum byte sent as 00 (as OpenRGB does, and the
//! maker's program in this frame, section 16.1) and a
//! reserved 00. Candela sends the frame row `0F 03 00 00 00 00 ll` + RGB (shown at
//! once, no show-frame command) and the firmware and serial reads `00 00 02` and
//! `00 00 00` ([`allowed_v4`]); never the effect (`C0`) or brightness (`C1`) forms.
//! Nothing is known that hands the headset its own lighting back, so the last
//! frame stays until it is switched off and on.

use super::layout::{self, Layout, Map, Part, Shape, part};
use super::protocol::{ARGB_CHANNELS, KeyStandard};
use super::{Clock, DRIVER, pause};
use crate::descriptors::Opened;
use crate::hid_util::{self, HidIo, classify};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Rgb, ZoneInfo,
};
use hidapi::HidApi;
use std::time::{Duration, Instant};

/// The V4 headsets' collection on interface 5 (section 2.5).
pub(super) const V4_USAGE: (u16, u16) = (0xFF14, 0x0001);

/// The memory format's groups (section 2.2), which decide the addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Group {
    /// Kraken 7.1: the logo on or off, no colour.
    Classic,
    A,
    B,
}

impl Group {
    /// Where the effect byte is (section 6.3).
    pub(super) fn effect_at(self) -> u16 {
        match self {
            Group::Classic | Group::A => 0x1008,
            Group::B => 0x172D,
        }
    }

    fn has_colour(self) -> bool {
        self != Group::Classic
    }

    /// The effect bytes Candela may write: off and static, and at stop the byte
    /// read at start when it is one section 6.3 names (the classic models know only
    /// off and on).
    fn writable(self, effect: u8) -> bool {
        match self {
            Group::Classic => matches!(effect, EFFECT_OFF | EFFECT_STATIC),
            Group::A | Group::B => KNOWN_EFFECTS.contains(&effect),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Format {
    Memory(Group),
    V4 { receiver: bool },
}

/// One Kraken product id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Headset {
    pub(super) pid: u16,
    pub(super) name: &'static str,
    pub(super) format: Format,
    parts: &'static [Part],
}

impl Headset {
    /// The product also has a cable id and a receiver id.
    fn has_twin(&self) -> bool {
        HEADSETS
            .iter()
            .any(|h| h.name == self.name && h.format != self.format)
    }
}

const fn memory(pid: u16, name: &'static str, group: Group) -> Headset {
    Headset {
        pid,
        name,
        format: Format::Memory(group),
        parts: if matches!(group, Group::Classic) {
            LOGO
        } else {
            HEADSET
        },
    }
}

const fn v4(pid: u16, name: &'static str, receiver: bool, parts: &'static [Part]) -> Headset {
    Headset {
        pid,
        name,
        format: Format::V4 { receiver },
        parts,
    }
}

const LOGO: &[Part] = &[part("Logo", 1)];
const HEADSET: &[Part] = &[part("Headset", 1)];
const KRAKEN_V4: &[Part] = &[part("Headset", 9)];
const BARRACUDA_X: &[Part] = &[part("Headset", 6)];
/// Columns 0 to 8 the headset, 9 the ears (section 2.5).
const KITTY_V3_PRO: &[Part] = &[part("Headset", 9), part("Ears", 1)];

/// The Kraken product ids of sections 2.2 and 2.5 that Candela opens, and those of
/// section 16.1 in the V4 format.
pub(super) static HEADSETS: &[Headset] = &[
    memory(0x0501, "Kraken 7.1", Group::Classic),
    memory(0x0506, "Kraken 7.1", Group::Classic),
    memory(0x0504, "Kraken 7.1 Chroma", Group::A),
    memory(0x0510, "Kraken 7.1 V2", Group::B),
    memory(0x0520, "Kraken Tournament Edition", Group::B),
    memory(0x0527, "Kraken Ultimate", Group::B),
    v4(0x056B, "Kraken V4", false, KRAKEN_V4),
    v4(0x056C, "Kraken V4", true, KRAKEN_V4),
    v4(0x0587, "Kraken Kitty V3 Pro", false, KITTY_V3_PRO),
    v4(0x0588, "Kraken Kitty V3 Pro", true, KITTY_V3_PRO),
    // Section 16.1.
    v4(0x0567, "Kraken V4 Pro", false, KRAKEN_V4),
    v4(0x0568, "Kraken V4 Pro", true, KRAKEN_V4),
    v4(0x0574, "Barracuda X Chroma", true, BARRACUDA_X),
];

/// The headsets that speak the V3 format (sections 2.4 and 16.3; `1532:0560` too,
/// which one source took for the memory format).
pub(super) const V3_IDS: [u16; 8] = [
    0x0549, 0x0533, 0x0537, 0x0554, 0x0560, 0x0582, 0x058A, 0x056D,
];

/// The headset with id `pid`.
pub(super) fn find(pid: u16) -> Option<&'static Headset> {
    HEADSETS.iter().find(|h| h.pid == pid)
}

// The memory format (sections 3, 4.2, 6.3).

/// The request, report id first, and the answer.
pub(super) const MEMORY_LEN: usize = 37;
pub(super) const ANSWER_LEN: usize = 33;
const REQUEST_ID: u8 = 0x04;
const ANSWER_ID: u8 = 0x05;
/// What to do (byte 1).
pub(super) const READ_RAM: u8 = 0x00;
pub(super) const READ_EEPROM: u8 = 0x20;
pub(super) const WRITE_RAM: u8 = 0x40;
/// Data bytes in a request.
const DATA_LEN: usize = 32;
/// The live colour: R, G, B and an intensity (section 6.3).
pub(super) const LIVE_COLOUR: u16 = 0x1189;
const FIRMWARE_AT: u16 = 0x0030;
const SERIAL_AT: u16 = 0x7F00;
const SERIAL_LEN: u8 = 0x16;
pub(super) const EFFECT_OFF: u8 = 0x00;
pub(super) const EFFECT_STATIC: u8 = 0x01;
/// Off, static, colour cycle, breathing with one, two and three colours.
const KNOWN_EFFECTS: [u8; 6] = [0x00, 0x01, 0x05, 0x0B, 0x19, 0x29];

/// A memory-format request: `op`, `count` bytes at `addr`, `data` for a write.
pub(super) fn memory_request(op: u8, addr: u16, count: u8, data: &[u8]) -> [u8; MEMORY_LEN] {
    debug_assert!(data.len() <= DATA_LEN);
    let mut r = [0u8; MEMORY_LEN];
    r[0] = REQUEST_ID;
    r[1] = op;
    r[2] = count;
    r[3..5].copy_from_slice(&addr.to_be_bytes());
    r[5..5 + data.len()].copy_from_slice(data);
    r
}

pub(super) fn write_ram(addr: u16, data: &[u8]) -> [u8; MEMORY_LEN] {
    memory_request(WRITE_RAM, addr, data.len() as u8, data)
}

pub(super) fn read_ram(addr: u16, count: u8) -> [u8; MEMORY_LEN] {
    memory_request(READ_RAM, addr, count, &[])
}

fn read_eeprom(addr: u16, count: u8) -> [u8; MEMORY_LEN] {
    memory_request(READ_EEPROM, addr, count, &[])
}

/// Whether section 6.3 describes `report` for a headset of `group`: the reads of
/// the effect byte and the live colour, the firmware and serial reads, and the
/// writes of the live colour (3 or 4 bytes at `11 89`) and of a known effect byte
/// at the group's address. Anything else, every other address and every other
/// "what to do" byte above all, is refused (section 11): this is the only gate to
/// the headset.
pub(super) fn allowed_memory(report: &[u8], group: Group) -> Result<(), String> {
    if report.len() != MEMORY_LEN {
        return Err(format!("{} bytes instead of {MEMORY_LEN}", report.len()));
    }
    if report[0] != REQUEST_ID {
        return Err(format!("report id {:02X}", report[0]));
    }
    let (op, count) = (report[1], report[2] as usize);
    let addr = u16::from_be_bytes([report[3], report[4]]);
    let data = &report[5..];
    if count > DATA_LEN {
        return Err(format!("byte count {count:#04X}"));
    }
    let effect = group.effect_at();
    let read_only = data.iter().all(|&b| b == 0);
    let ok = match op {
        READ_RAM => {
            read_only
                && ((addr == effect && count == 1)
                    || (group.has_colour() && addr == LIVE_COLOUR && count == 4))
        }
        READ_EEPROM => {
            read_only
                && ((addr == FIRMWARE_AT && count == 2)
                    || (addr == SERIAL_AT && count == SERIAL_LEN as usize))
        }
        WRITE_RAM => {
            data[count..].iter().all(|&b| b == 0)
                && ((addr == effect && count == 1 && group.writable(data[0]))
                    || (group.has_colour() && addr == LIVE_COLOUR && matches!(count, 3 | 4)))
        }
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{op:02X} {count:02X} at {addr:04X} is not in the allow-list"
        ))
    }
}

// The V4 format (sections 3, 4.3, 6.4).

pub(super) const V4_LEN: usize = 64;
const V4_ID: u8 = 0x02;
pub(super) const V4_TID: u8 = 0x60;
const V4_AT_SIZE: usize = 6;
const V4_AT_CLASS: usize = 7;
const V4_AT_ID: usize = 8;
const V4_AT_FLAG: usize = 9;
const V4_AT_ARGS: usize = 10;
const V4_ARGS: usize = 52;
const V4_AT_CHECKSUM: usize = 62;
/// LEDs one frame row can carry: 5 + 15 × 3 = 50 of the 52 argument bytes.
pub(super) const V4_MAX_LEDS: usize = 15;
/// Arg 0 of the `00 00` reads: the firmware version, the serial number.
pub(super) const V4_FIRMWARE: u8 = 0x02;
pub(super) const V4_SERIAL: u8 = 0x00;

fn v4_flag(receiver: bool) -> u8 {
    if receiver { 0x80 } else { 0x00 }
}

fn v4_request(receiver: bool, class: u8, id: u8, size: usize, args: &[u8]) -> [u8; V4_LEN] {
    debug_assert!(args.len() <= size && size <= V4_ARGS);
    let mut r = [0u8; V4_LEN];
    r[0] = V4_ID;
    r[2] = V4_TID;
    r[V4_AT_SIZE] = size as u8;
    r[V4_AT_CLASS] = class;
    r[V4_AT_ID] = id;
    r[V4_AT_FLAG] = v4_flag(receiver);
    r[V4_AT_ARGS..V4_AT_ARGS + args.len()].copy_from_slice(args);
    // The checksum byte stays 00, as OpenRGB sends it (section 5).
    r
}

/// One frame row with every LED: `0F 03`, size 5 + 3n, `00 00 00 00 ll` + RGB.
pub(super) fn v4_frame(receiver: bool, colors: &[Rgb]) -> [u8; V4_LEN] {
    debug_assert!((1..=V4_MAX_LEDS).contains(&colors.len()));
    let args: Vec<u8> = [0, 0, 0, 0, colors.len() as u8 - 1]
        .into_iter()
        .chain(colors.iter().flat_map(|c| [c.r, c.g, c.b]))
        .collect();
    v4_request(receiver, 0x0F, 0x03, args.len(), &args)
}

/// The firmware ([`V4_FIRMWARE`]) or serial ([`V4_SERIAL`]) read: `00 00`, size 04.
pub(super) fn v4_read(receiver: bool, what: u8) -> [u8; V4_LEN] {
    v4_request(receiver, 0x00, 0x00, 0x04, &[what])
}

/// Whether section 6.4 describes `report` for a headset on the cable
/// (`receiver` false) or its receiver: the frame row and the two reads, with the
/// header as section 4.3 lays it out. The effect and brightness forms of `00 00`
/// (`C0`, `C1`) and everything else are refused (section 11).
pub(super) fn allowed_v4(report: &[u8], receiver: bool) -> Result<(), String> {
    if report.len() != V4_LEN {
        return Err(format!("{} bytes instead of {V4_LEN}", report.len()));
    }
    let header = [
        report[0],
        report[1],
        report[2],
        report[3],
        report[4],
        report[5],
        report[V4_AT_FLAG],
        report[V4_AT_CHECKSUM],
        report[V4_LEN - 1],
    ];
    if header != [V4_ID, 0, V4_TID, 0, 0, 0, v4_flag(receiver), 0, 0] {
        return Err("report id, status, transaction id, packet count, protocol type, wireless flag, \
             checksum or reserved byte not as section 4.3 says"
            .into());
    }
    let size = report[V4_AT_SIZE] as usize;
    if size > V4_ARGS {
        return Err(format!("data size {size:#04X}"));
    }
    let args = &report[V4_AT_ARGS..V4_AT_ARGS + V4_ARGS];
    if args[size..].iter().any(|&b| b != 0) {
        return Err("bytes past the data size".into());
    }
    let a = &args[..size];
    let ok = match (report[V4_AT_CLASS], report[V4_AT_ID]) {
        (0x0F, 0x03) => {
            size >= 8
                && a[..4] == [0, 0, 0, 0]
                && (a[4] as usize) < V4_MAX_LEDS
                && size == 5 + 3 * (a[4] as usize + 1)
        }
        (0x00, 0x00) => {
            size == 0x04 && matches!(a[0], V4_FIRMWARE | V4_SERIAL) && a[1..] == [0, 0, 0]
        }
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{:02X} {:02X} with these arguments is not in the allow-list",
            report[V4_AT_CLASS], report[V4_AT_ID]
        ))
    }
}

// The device.

/// Pauses the formats need (section 8).
#[derive(Clone, Copy, Debug)]
pub(super) struct Timing {
    /// Memory format: from a read request to looking for its answer.
    answer: Duration,
    /// Memory format: after the writes at stop, per byte written.
    per_byte: Duration,
    /// V4: before a request whose reply is read, and before reading it.
    v4_before: Duration,
    v4_read: Duration,
}

impl Timing {
    const REAL: Timing = Timing {
        answer: Duration::from_millis(25),
        per_byte: Duration::from_millis(15),
        v4_before: Duration::from_millis(2),
        v4_read: Duration::from_millis(5),
    };
    #[cfg(test)]
    pub(super) const QUICK: Timing = Timing {
        answer: Duration::ZERO,
        per_byte: Duration::ZERO,
        v4_before: Duration::ZERO,
        v4_read: Duration::ZERO,
    };
}

/// Memory format: at most one colour change per this long (section 8, a guess
/// while question 16 is open).
pub(super) const UPDATE_EVERY: Duration = Duration::from_millis(100);
/// How long one read of an input report may wait.
const READ_TIMEOUT_MS: i32 = 100;
/// Input reports looked at for one answer.
const READS: usize = 4;
/// Stale input reports dropped before a request at most.
const DRAIN: usize = 16;
/// Memory format: only lighting that stands still, at most one colour this often
/// (nobody knows whether the headset copies the writes to its EEPROM).
const STILL_MEMORY: Duration = Duration::from_secs(1);
const FPS_V4: f32 = 30.0;
/// Memory format: a colour that came too soon goes out with the next keepalive.
const FLUSH_EVERY: Duration = Duration::from_secs(1);
const REPEAT_V4: Duration = Duration::from_secs(5);

const NOTE_MEMORY: &str = "Still colours only: a moving effect shows as one colour that stands still, \
    because nobody knows whether the headset copies each colour to its own memory. When Candela stops, the \
    headset's own effect comes back.";
const NOTE_CLASSIC: &str = "This Kraken has no colour: its logo is on for any colour but black.";
const NOTE_V4: &str = "Candela saves nothing on the headset. When Candela stops, its last colours stay \
    until the headset is switched off and on, which brings its own lighting back.";

/// A Kraken headset in the memory or the V4 format.
pub(super) struct Kraken<I: HidIo> {
    io: I,
    headset: &'static Headset,
    info: DeviceInfo,
    map: Map,
    timing: Timing,
    clock: Clock,
    taken: bool,
    /// Memory format: the effect byte and the live colour read at start.
    saved_effect: Option<u8>,
    saved_live: Option<[u8; 4]>,
    /// Memory format: the colour shown last and when it was sent.
    shown: Option<Rgb>,
    shown_at: Option<Instant>,
    /// Memory format: a colour that came too soon after the last one.
    waiting: Option<Rgb>,
    /// V4: the last frame, sent again by the keepalive.
    last: Option<Vec<Rgb>>,
}

impl<I: HidIo> Kraken<I> {
    pub(super) fn connect(
        io: I,
        headset: &'static Headset,
        meta: super::Meta,
        clock: Clock,
        timing: Timing,
    ) -> DeviceResult<Self> {
        if V3_IDS.contains(&meta.pid) {
            return Err(DeviceError::Unsupported(format!(
                "1532:{:04x} is a Kraken of the V3 family, which speaks another format; Candela leaves it alone",
                meta.pid
            )));
        }
        let suffix = match headset.format {
            Format::V4 { .. } if !headset.has_twin() => "",
            Format::V4 { receiver: true } => " (wireless)",
            Format::V4 { receiver: false } => " (wired)",
            Format::Memory(_) => "",
        };
        let map = layout::build(
            Layout::Row {
                parts: headset.parts,
                shape: Shape::Parts,
                alt: None,
            },
            KeyStandard::Unknown,
            false,
            &[0; ARGB_CHANNELS],
        );
        let mut k = Self {
            io,
            headset,
            info: DeviceInfo {
                id: meta.id,
                name: format!("Razer {}{suffix}", headset.name),
                vendor: "Razer".into(),
                kind: DeviceKind::Headset,
                driver: DRIVER.into(),
                location: meta.location,
                serial: meta.serial,
                firmware: None,
                product: None,
            },
            map,
            timing,
            clock,
            taken: false,
            saved_effect: None,
            saved_live: None,
            shown: None,
            shown_at: None,
            waiting: None,
            last: None,
        };
        k.read_identity()?;
        Ok(k)
    }

    /// Firmware version and serial number (sections 6.3, 6.4, 10); a headset that
    /// doesn't answer them is opened all the same.
    fn read_identity(&mut self) -> DeviceResult<()> {
        let (firmware, serial) = match self.headset.format {
            Format::Memory(_) => {
                // OpenRazer's reading of the firmware (answer bytes 1 and 2, BCD);
                // OpenRGB reads bytes 2 and 3 (question 14).
                let firmware = self
                    .ask_memory(&read_eeprom(FIRMWARE_AT, 2))?
                    .map(|d| format!("{:x}.{:02x}", d[0], d[1]));
                let serial = self
                    .ask_memory(&read_eeprom(SERIAL_AT, SERIAL_LEN))?
                    .and_then(|d| ascii(&d[..SERIAL_LEN as usize]));
                (firmware, serial)
            }
            Format::V4 { receiver } => {
                let firmware = self
                    .ask_v4(&v4_read(receiver, V4_FIRMWARE))?
                    .map(|r| format!("{}.{}.{}.{}", r[13], r[14], r[15], r[16]));
                let serial = self
                    .ask_v4(&v4_read(receiver, V4_SERIAL))?
                    .and_then(|r| ascii(&r[13..29]));
                (firmware, serial)
            }
        };
        self.info.firmware = firmware;
        if self.info.serial.is_none() {
            self.info.serial = serial;
        }
        Ok(())
    }

    /// Sends `report` if its format's allow-list lets it through.
    fn send(&mut self, report: &[u8]) -> DeviceResult<()> {
        let check = match self.headset.format {
            Format::Memory(group) => allowed_memory(report, group),
            Format::V4 { receiver } => allowed_v4(report, receiver),
        };
        check.map_err(|why| {
            DeviceError::Protocol(format!("Candela refused to send a report to the headset: {why}"))
        })?;
        self.io.write(report).map_err(classify)?;
        Ok(())
    }

    /// Drops input reports the headset sent by itself, so an answer isn't confused
    /// with an older report.
    fn drain(&mut self) -> DeviceResult<()> {
        let mut buf = [0u8; V4_LEN];
        for _ in 0..DRAIN {
            match self.io.read_timeout(&mut buf, 0).map_err(classify) {
                Ok(n) if n > 0 => {}
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                _ => break,
            }
        }
        Ok(())
    }

    /// The first input report with id `id` (and, for V4, the request's class and
    /// id), at most [`READS`] reports later.
    fn answer(&mut self, id: u8, len: usize, request: &[u8]) -> DeviceResult<Option<[u8; V4_LEN]>> {
        let mut buf = [0u8; V4_LEN];
        for _ in 0..READS {
            match self.io.read_timeout(&mut buf, READ_TIMEOUT_MS).map_err(classify) {
                Ok(n) if n >= len && buf[0] == id => {
                    let v4 = id == V4_ID;
                    if !v4 || buf[V4_AT_CLASS..=V4_AT_ID] == request[V4_AT_CLASS..=V4_AT_ID] {
                        return Ok(Some(buf));
                    }
                }
                Ok(n) if n > 0 => {}
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                _ => break,
            }
        }
        Ok(None)
    }

    /// A memory-format read and its 32 data bytes (section 7.3: 25 ms, then the
    /// next input report 05).
    fn ask_memory(&mut self, req: &[u8; MEMORY_LEN]) -> DeviceResult<Option<[u8; DATA_LEN]>> {
        self.drain()?;
        self.send(req)?;
        pause(self.timing.answer);
        Ok(self.answer(ANSWER_ID, ANSWER_LEN, req)?.map(|b| {
            let mut d = [0u8; DATA_LEN];
            d.copy_from_slice(&b[1..ANSWER_LEN]);
            d
        }))
    }

    /// A V4 read and its reply (section 7.4: 2 ms before sending, 5 ms before
    /// reading).
    fn ask_v4(&mut self, req: &[u8; V4_LEN]) -> DeviceResult<Option<[u8; V4_LEN]>> {
        pause(self.timing.v4_before);
        self.drain()?;
        self.send(req)?;
        pause(self.timing.v4_read);
        self.answer(V4_ID, V4_LEN, req)
    }

    /// Memory format: sends the waiting colour unless it is what the headset shows
    /// already, or the last one went out less than [`UPDATE_EVERY`] ago (then it
    /// waits for the next frame or keepalive).
    fn flush(&mut self) -> DeviceResult<()> {
        let Format::Memory(group) = self.headset.format else {
            return Ok(());
        };
        let Some(color) = self.waiting else {
            return Ok(());
        };
        // The classic models know only on and off.
        let color = if group.has_colour() || color == Rgb::BLACK {
            color
        } else {
            Rgb::WHITE
        };
        if self.shown == Some(color) {
            self.waiting = None;
            return Ok(());
        }
        let now = self.clock.now();
        if self
            .shown_at
            .is_some_and(|at| now.saturating_duration_since(at) < UPDATE_EVERY)
        {
            return Ok(());
        }
        // Section 7.3, step 2: the colour, then effect 01, back to back.
        if group.has_colour() {
            self.send(&write_ram(LIVE_COLOUR, &[color.r, color.g, color.b]))?;
            self.send(&write_ram(group.effect_at(), &[EFFECT_STATIC]))?;
        } else {
            let effect = if color == Rgb::BLACK {
                EFFECT_OFF
            } else {
                EFFECT_STATIC
            };
            self.send(&write_ram(group.effect_at(), &[effect]))?;
        }
        self.shown = Some(color);
        self.shown_at = Some(now);
        self.waiting = None;
        Ok(())
    }

    fn send_v4_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let Format::V4 { receiver } = self.headset.format else {
            return Ok(());
        };
        let rows = self.map.rows_of(colors);
        self.send(&v4_frame(receiver, &rows[0]))
    }
}

/// ASCII text up to the first 00, trimmed; `None` when empty.
fn ascii(bytes: &[u8]) -> Option<String> {
    let text: String = bytes
        .iter()
        .take_while(|&&b| b != 0)
        .filter(|b| b.is_ascii_graphic() || **b == b' ')
        .map(|&b| b as char)
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

impl<I: HidIo> Device for Kraken<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.map.zones
    }

    fn capabilities(&self) -> Capabilities {
        match self.headset.format {
            Format::Memory(group) => {
                let caps = Capabilities::still(STILL_MEMORY)
                    .with_keepalive(FLUSH_EVERY)
                    .with_note(NOTE_MEMORY);
                if group.has_colour() {
                    caps
                } else {
                    caps.with_note(NOTE_CLASSIC)
                }
            }
            Format::V4 { .. } => Capabilities::live(FPS_V4)
                .with_keepalive(REPEAT_V4)
                .with_note(NOTE_V4),
        }
    }

    /// Memory format: reads the effect byte and the live colour to put back at stop
    /// (section 7.3, step 1). V4: nothing to read (section 7.4).
    fn start(&mut self) -> DeviceResult<()> {
        self.taken = true;
        self.shown = None;
        self.shown_at = None;
        self.waiting = None;
        self.saved_effect = None;
        self.saved_live = None;
        let Format::Memory(group) = self.headset.format else {
            return Ok(());
        };
        self.saved_effect = self
            .ask_memory(&read_ram(group.effect_at(), 1))?
            .map(|d| d[0])
            .filter(|&e| group.writable(e));
        if group.has_colour() {
            self.saved_live = self
                .ask_memory(&read_ram(LIVE_COLOUR, 4))?
                .map(|d| [d[0], d[1], d[2], d[3]]);
        }
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.map.led_count() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {}",
                colors.len(),
                self.map.led_count()
            )));
        }
        match self.headset.format {
            Format::Memory(_) => {
                self.waiting = Some(colors[0]);
                self.flush()
            }
            Format::V4 { .. } => {
                self.last = Some(colors.to_vec());
                self.send_v4_frame(colors)
            }
        }
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        match self.headset.format {
            Format::Memory(_) => self.flush(),
            Format::V4 { .. } => match self.last.clone() {
                Some(last) => self.send_v4_frame(&last),
                None => Ok(()),
            },
        }
    }

    /// Memory format: the live colour, then the effect byte read at start, then
    /// 15 ms per byte written (section 7.3, step 3). V4: nothing is known to send
    /// (section 7.4).
    fn stop(&mut self) -> DeviceResult<()> {
        if !std::mem::take(&mut self.taken) {
            return Ok(());
        }
        let Format::Memory(group) = self.headset.format else {
            return Ok(());
        };
        let mut written = 0u32;
        if let Some(live) = self.saved_live.take() {
            self.send(&write_ram(LIVE_COLOUR, &live))?;
            written += live.len() as u32;
        }
        if let Some(effect) = self.saved_effect.take() {
            self.send(&write_ram(group.effect_at(), &[effect]))?;
            written += 1;
        }
        pause(self.timing.per_byte * written);
        Ok(())
    }
}

/// Opens a Kraken headset on its matched interface.
pub(super) fn open(api: &HidApi, info: &hidapi::DeviceInfo, headset: &'static Headset) -> Opened {
    let io = match hid_util::open_device(api, info) {
        Ok(io) => io,
        Err(e) => return (Err(e), Vec::new()),
    };
    let meta = super::Meta::of(info);
    match Kraken::connect(io, headset, meta, Clock::default(), Timing::REAL) {
        Ok(device) => (Ok(Box::new(device)), Vec::new()),
        Err(e) => (Err(e.to_string()), Vec::new()),
    }
}

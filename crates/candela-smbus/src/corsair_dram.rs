//! Corsair DDR5 memory lighting (Dominator Titanium, Dominator Platinum, Vengeance).
//!
//! What the stick's controller expects, learned from OpenRGB's Corsair DRAM driver
//! and OpenLinkHub's memory driver:
//!
//! - One controller per stick, at 0x18..=0x1F on the chipset SMBus (DDR5). Nothing
//!   else is ever touched: the SPD EEPROMs at 0x50..=0x57 in particular.
//! - Identification (OpenRGB): register 0x43 reads 0x1A..=0x1C and 0x44 reads 1, 3
//!   or 4. Then writing 0x00 to 0x61 selects the device-information block and 0x00
//!   to 0x21 rewinds it; 32 reads of 0x40 return it and 0x42 its CRC-8. Bytes 2..4
//!   are the product id, 8..12 the firmware version and 28 the protocol version
//!   (direct mode needs 4 or newer).
//! - A direct frame is `[N][R G B] x N[CRC-8]` with the CRC (polynomial 0x07, init
//!   0) over everything before it. Its first 32 bytes go as an SMBus block write to
//!   register 0x31 and the rest to 0x32. There is no command to enter or leave
//!   direct mode.
//! - Effects are changed through a configuration buffer committed with register
//!   0x82, which very likely persists in the controller's flash. This driver never
//!   writes register 0x82, nor any effect configuration.
//!
//! # Other programs on the bus
//!
//! On Windows every transaction holds the global SMBus mutex, which OpenRGB takes
//! too (HWiNFO and AIDA64 are said to; whether iCUE does isn't known). The information block is read as one sequence (one
//! hold of the mutex), and so is a frame's two blocks: another program can't
//! select or rewind the buffer half way through. Where a stick may be (the mutex
//! wasn't had in time, the block's CRC failed, or the firmware's memory table lists
//! more Corsair sticks than answered, when an address that was silent or read
//! other values is tried again too: a transfer another program spoiled reads
//! wrong values) detection tries again in up to three more rounds, all within
//! [`RETRY_BUDGET`]. Sticks that still don't answer get a note, and the caller
//! looks again later ([`Missing::look`]) without touching the sticks that run.
//! Every try is reads only until Corsair's signature is read.
//!
//! Each stick can be left to another program (the `lit_by` option): it keeps its
//! place and zone, without LEDs, and gets no frames.
//!
//! N, the LED count, is the open question: OpenRGB sends 12 for Dominator
//! Titanium (its Dominator Platinum value) and OpenLinkHub 11; Corsair specifies 11
//! LEDs, so the count is an option with 11 as the default.
//!
//! Dominator Titanium sticks are laid out like the real module (see
//! [`candela_core::products::corsair::dominator_titanium`]): 11 LEDs along the
//! removable top bar, which can be mounted either way round (the `reverse` option)
//! or replaced by a finned top without LEDs (the `fitted` option; the stick then
//! gets no frames at all).
//!
//! # One device for all the sticks
//!
//! The sticks make one device, "Memory" ([`CorsairMemory`]), as iCUE shows a kit:
//! a zone per stick, drawn side by side in the board's slots
//! ([`candela_core::products::corsair::memory`]), every stick's options under its
//! name. So an effect, or a gauge filling in an order picked on its LEDs, covers
//! all of them at once. Its `memory_slots` setup says which stick is in which slot
//! (the zones, and the order colours are sent in, follow the slots) and how the
//! drawing is turned.
//!
//! One SMBus segment has room for eight sticks: DDR5 modules take their address
//! from three strap pins, so 0x18..=0x1F (and the SPD hubs 0x50..=0x57) repeat on
//! every segment. That covers every AMD board (Threadripper Pro has eight slots, one
//! per channel). Boards with more slots spread them over segments behind a mux or
//! on the processor's own SMBus (Intel Xeon), which Candela has no backend for yet;
//! [`CorsairMemory::from_segments`] already joins the sticks of several.

use crate::bus::{Op, SharedBus, bus_seconds, paced_fps};
use candela_core::products::catalog::{DOMINATOR_TITANIUM, MEMORY};
use candela_core::products::corsair::dominator_titanium::{self, DominatorTitanium};
use candela_core::products::corsair::memory::{KitStick, MemoryKit, SlotLayout, Stick};
use candela_core::products::{Drawing, Model as BuiltModel, ProductModel};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult, Rgb,
    Setup, ZoneInfo, ZoneLayout,
};
use candela_core::Resend;
use serde_json::Value;
use std::time::{Duration, Instant};

/// Driver name, used in device ids and `disabled_drivers`.
pub const DRIVER: &str = "corsair_dram";
/// First and last address of a DDR5 stick's lighting controller.
pub const FIRST_ADDRESS: u8 = 0x18;
pub const LAST_ADDRESS: u8 = 0x1F;

pub(crate) const REG_ID_A: u8 = 0x43;
pub(crate) const REG_ID_B: u8 = 0x44;
pub(crate) const ID_A: [u8; 3] = [0x1A, 0x1B, 0x1C];
pub(crate) const ID_B: [u8; 3] = [0x01, 0x03, 0x04];
const REG_SELECT_INFO: u8 = 0x61;
const REG_START_TRANSFER: u8 = 0x21;
const REG_READ_NEXT: u8 = 0x40;
const REG_CHECKSUM: u8 = 0x42;
const REG_DIRECT_FIRST: u8 = 0x31;
const REG_DIRECT_SECOND: u8 = 0x32;
pub(crate) const INFO_LEN: usize = 32;
pub(crate) const MIN_DIRECT_PROTOCOL: u8 = 4;
const BLOCK: usize = 32;
/// Largest LED count accepted: a 38-byte frame, two block writes.
pub const MAX_LEDS: usize = 12;
/// Pause between probed addresses, as OpenRGB does.
pub const PROBE_GAP: Duration = Duration::from_millis(10);

const OPT_LED_COUNT: &str = "led_count";
const OPT_REVERSE: &str = "reverse";
use candela_core::products::corsair::memory::{LIT_BY_CANDELA, LIT_BY_OTHER, OPT_LIT_BY};

const LIT_BY_HELP: &str = "Another program: Candela sends this stick nothing, so iCUE or another \
program can light it on its own while Candela lights the other sticks. Saved like the stick's other options.";

/// Every address that may be probed or written.
pub fn addresses() -> impl Iterator<Item = u8> {
    FIRST_ADDRESS..=LAST_ADDRESS
}

/// CRC-8 with polynomial 0x07 and initial value 0 (the SMBus PEC algorithm).
pub fn crc8(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |crc, &byte| {
        (0..8).fold(crc ^ byte, |c, _| {
            if c & 0x80 != 0 {
                (c << 1) ^ 0x07
            } else {
                c << 1
            }
        })
    })
}

/// A stick model, recognised by the product id in its device information.
#[derive(Debug, PartialEq, Eq)]
pub struct DramModel {
    pub name: &'static str,
    pub pids: &'static [u16],
    /// Default LED count.
    pub leds: usize,
    /// Whether LED 1 is at the far end (OpenRGB reverses these models).
    pub reverse: bool,
    /// The references disagree on the LED count (Dominator Titanium: 11 or 12).
    pub disputed_led_count: bool,
    pub led_count_help: &'static str,
}

const TITANIUM_HELP: &str = "How many LEDs every frame carries (the frame's first byte). \
Corsair specifies 11 LEDs and OpenLinkHub sends 11; OpenRGB sends 12 (its Dominator Platinum \
value). Try 12 only if the stick stays dark with 11.";

const LED_COUNT_HELP: &str = "How many LEDs every frame carries (the frame's first byte). The \
default is this model's LED count in OpenRGB and OpenLinkHub.";

const REVERSE_HELP: &str = "Which end of the stick is LED 1. OpenRGB reverses Dominator \
Platinum and Titanium sticks; flip this if gradients run the wrong way.";

/// DDR5 models (product ids and LED counts from OpenRGB and OpenLinkHub).
pub const MODELS: &[DramModel] = &[
    DramModel {
        name: "Corsair Dominator Titanium RGB DDR5",
        pids: &[0x0800, 0x0801, 0x0810, 0x0811],
        leds: 11,
        reverse: true,
        disputed_led_count: true,
        led_count_help: TITANIUM_HELP,
    },
    DramModel {
        name: "Corsair Dominator Platinum RGB DDR5",
        pids: &[0x0600, 0x0601],
        leds: 12,
        reverse: true,
        disputed_led_count: false,
        led_count_help: LED_COUNT_HELP,
    },
    DramModel {
        name: "Corsair Vengeance RGB DDR5",
        pids: &[0x0700, 0x0701, 0x0900, 0x0901, 0x0910, 0x0911],
        leds: 10,
        reverse: false,
        disputed_led_count: false,
        led_count_help: LED_COUNT_HELP,
    },
    DramModel {
        name: "Corsair Vengeance RGB DDR5 Shugo Series",
        pids: &[0x0A00, 0x0A01, 0x0A10, 0x0A11],
        leds: 10,
        reverse: false,
        disputed_led_count: false,
        led_count_help: LED_COUNT_HELP,
    },
    DramModel {
        name: "Corsair Vengeance RGB RS DDR5",
        pids: &[0x0B00, 0x0B01],
        leds: 6,
        reverse: false,
        disputed_led_count: false,
        led_count_help: LED_COUNT_HELP,
    },
];

/// The decoded device-information block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControllerInfo {
    pub vid: u16,
    pub pid: u16,
    pub firmware: String,
    pub protocol: u8,
}

pub fn parse_info(raw: &[u8; INFO_LEN]) -> ControllerInfo {
    ControllerInfo {
        vid: u16::from_le_bytes([raw[0], raw[1]]),
        pid: u16::from_le_bytes([raw[2], raw[3]]),
        firmware: format!(
            "{}.{}.{}",
            raw[9],
            raw[8],
            u16::from_le_bytes([raw[10], raw[11]])
        ),
        protocol: raw[28],
    }
}

/// What the identification reads found at an address.
#[derive(Debug)]
pub enum Probe {
    /// Registers 0x43 and 0x44 hold Corsair's values.
    Corsair,
    /// Something answered with other values: not a Corsair controller.
    Other,
    /// Nothing answered: no device there, or the bus was busy (another program
    /// held the SMBus mutex too long, a transfer failed).
    Silent(DeviceError),
}

/// OpenRGB's identification: register 0x43, then 0x44 only when 0x43 holds a
/// Corsair value, so a chip that isn't Corsair's is read at one register only.
/// Nothing is written. Both are plain register reads, which another program's
/// transactions in between can't change.
pub fn probe(bus: &SharedBus, addr: u8) -> Probe {
    match bus.read_byte_data(addr, REG_ID_A) {
        Err(e) => Probe::Silent(e),
        Ok(a) if !ID_A.contains(&a) => Probe::Other,
        Ok(_) => match bus.read_byte_data(addr, REG_ID_B) {
            Err(e) => Probe::Silent(e),
            Ok(b) if ID_B.contains(&b) => Probe::Corsair,
            Ok(_) => Probe::Other,
        },
    }
}

/// The device-information read: select the block, rewind it, its 32 bytes and
/// its CRC-8.
pub fn info_ops(addr: u8) -> Vec<Op> {
    let mut ops = vec![
        Op::WriteByteData { addr, cmd: REG_SELECT_INFO, value: 0x00 },
        Op::WriteByteData { addr, cmd: REG_START_TRANSFER, value: 0x00 },
    ];
    ops.extend((0..INFO_LEN).map(|_| Op::ReadByteData { addr, cmd: REG_READ_NEXT }));
    ops.push(Op::ReadByteData { addr, cmd: REG_CHECKSUM });
    ops
}

/// Reads the device-information block and checks its CRC. The two writes only
/// select and rewind the controller's read buffer. All 35 transactions go as one
/// sequence ([`SharedBus::execute_all`]: one hold of the global SMBus mutex on
/// Windows, about 15 ms), so no other program can select or rewind the buffer
/// half way through.
pub fn read_info(bus: &SharedBus, addr: u8) -> DeviceResult<[u8; INFO_LEN]> {
    checked_info(bus.execute_all(info_ops(addr))?)
}

/// The information block in the replies to [`info_ops`], if its CRC fits.
pub(crate) fn checked_info(replies: Vec<crate::bus::Reply>) -> DeviceResult<[u8; INFO_LEN]> {
    let short = || DeviceError::Protocol("the bus returned too few replies".into());
    let mut bytes = replies.into_iter().skip(2).map(crate::bus::Reply::into_byte);
    let mut raw = [0u8; INFO_LEN];
    for byte in &mut raw {
        *byte = bytes.next().ok_or_else(short)??;
    }
    let reported = bytes.next().ok_or_else(short)??;
    let calculated = crc8(&raw);
    if reported != calculated {
        return Err(DeviceError::Protocol(format!(
            "device information checksum mismatch (controller 0x{reported:02X}, calculated 0x{calculated:02X})"
        )));
    }
    Ok(raw)
}

/// A direct frame for `colors` (one per LED; the frame's LED count is
/// `colors.len()`), reversed when the model counts from the other end.
pub fn frame_packet(colors: &[Rgb], reverse: bool) -> Vec<u8> {
    let mut packet = Vec::with_capacity(colors.len() * 3 + 2);
    packet.push(colors.len() as u8);
    let mut push = |c: &Rgb| packet.extend([c.r, c.g, c.b]);
    if reverse {
        colors.iter().rev().for_each(&mut push);
    } else {
        colors.iter().for_each(&mut push);
    }
    packet.push(crc8(&packet));
    packet
}

/// The block writes that carry `packet`: the first 32 bytes to 0x31, the rest to 0x32.
pub fn frame_ops(addr: u8, packet: &[u8]) -> Vec<Op> {
    let (first, rest) = packet.split_at(packet.len().min(BLOCK));
    let mut ops = vec![Op::WriteBlockData {
        addr,
        cmd: REG_DIRECT_FIRST,
        data: first.to_vec(),
    }];
    if !rest.is_empty() {
        ops.push(Op::WriteBlockData {
            addr,
            cmd: REG_DIRECT_SECOND,
            data: rest.to_vec(),
        });
    }
    ops
}

/// Highest frame rate for one stick with `leds` LEDs at the chipset SMBus's
/// default 93.75 kHz plus 0.5 ms of host overhead per transaction, keeping each
/// stick under 5 % of the bus so sensor tools are not crowded out.
pub fn max_fps(leds: usize) -> f32 {
    let packet = vec![0u8; leds * 3 + 2];
    paced_fps(
        bus_seconds(&frame_ops(FIRST_ADDRESS, &packet), 93_750.0, 0.0005),
        0.05,
        2.0,
        10.0,
    )
}

/// How long detection waits: between probed addresses, and before each further
/// round of tries at the addresses that may hold a stick.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    pub gap: Duration,
    pub rounds: [Duration; 3],
}

impl Pace {
    /// 10 ms between addresses (as OpenRGB), then up to three more rounds after
    /// 25, 75 and 200 ms.
    pub const NORMAL: Pace = Pace {
        gap: PROBE_GAP,
        rounds: [Duration::from_millis(25), Duration::from_millis(75), Duration::from_millis(200)],
    };
    /// No waiting at all (tests).
    pub const NONE: Pace = Pace { gap: Duration::ZERO, rounds: [Duration::ZERO; 3] };
}

/// Most time the further rounds may add to a detection, waits and tries together
/// (a try that waits for the SMBus mutex takes up to 250 ms): it is checked
/// before each round.
pub const RETRY_BUDGET: Duration = Duration::from_millis(600);

/// The Corsair DDR5 sticks the firmware's memory table lists, by their slot
/// names: what detection should find.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Expected {
    pub slots: Vec<String>,
}

impl Expected {
    pub fn count(&self) -> usize {
        self.slots.len()
    }
}

/// Corsair's JEDEC maker id (bank 3, code 0x9E) as the memory table gives it: the
/// count of continuation codes, then the code, parity bits left out.
const CORSAIR_ID: [u8; 2] = [0x02, 0x1E];

/// SMBIOS memory types.
const SMBIOS_DDR4: u8 = 0x1A;
const SMBIOS_DDR5: u8 = 0x22;

/// Whether the firmware's memory table lists nothing but DDR4 sticks. This driver's
/// addresses are the sticks' thermal sensors then (and Corsair's DDR4 sticks have
/// their lighting elsewhere, [`crate::dram_lighting`]): nothing is probed.
fn ddr4_board(table: &[u8]) -> bool {
    let sticks = crate::dram_lighting::memory_devices(table);
    !sticks.is_empty() && sticks.iter().all(|d| d.memory_type == SMBIOS_DDR4)
}

/// Why this driver's addresses mustn't be probed on this board, if they mustn't
/// (dram-lighting.md, section 11 and section 14, question 34): the firmware's
/// memory table must say DDR5 for every filled slot, and where it names the
/// sticks' makers, a Corsair stick must be among them. "Not all DDR4" isn't
/// enough: on a DDR4 board 0x18-0x1F are the sticks' thermal sensors.
fn not_this_board(table: Option<&[u8]>) -> Option<&'static str> {
    let Some(table) = table else {
        return Some("the firmware's memory table couldn't be read, so it isn't known that this board holds DDR5");
    };
    let sticks = crate::dram_lighting::memory_devices(table);
    if sticks.is_empty() {
        return Some("the firmware's memory table lists no sticks, so it isn't known that this board holds DDR5");
    }
    if !sticks.iter().all(|d| d.memory_type == SMBIOS_DDR5) {
        return Some("the firmware's memory table doesn't say DDR5 for every stick");
    }
    let makers_named = sticks.iter().any(|d| d.maker_id.is_some() || !d.maker.trim().is_empty());
    if makers_named && expected_sticks(table).count() == 0 {
        return Some("the firmware's memory table names no Corsair stick");
    }
    None
}

/// Whether a memory-table part number is Corsair's: their memory part numbers
/// start with "CM" and a letter (CMT, CMP, CMH, CMK, ...).
fn corsair_part(part: &str) -> bool {
    let p = part.trim().as_bytes();
    p.len() > 3 && p[..2].eq_ignore_ascii_case(b"CM") && p[2].is_ascii_alphabetic()
}

/// The Corsair DDR5 sticks in the firmware's memory table (raw SMBIOS as Windows
/// gives it), by the maker id, the manufacturer string or, where the firmware
/// names no maker, the part number. Reads nothing but the table.
pub fn expected_sticks(table: &[u8]) -> Expected {
    let slots = crate::dram_lighting::memory_devices(table)
        .into_iter()
        .filter(|d| d.memory_type == SMBIOS_DDR5)
        .filter(|d| {
            d.maker_id.is_some_and(|id| [id[0] & 0x7F, id[1] & 0x7F] == CORSAIR_ID)
                || d.maker.to_ascii_lowercase().contains("corsair")
                || corsair_part(&d.part)
        })
        .map(|d| if d.slot.is_empty() { "slot unknown".to_string() } else { d.slot })
        .collect();
    Expected { slots }
}

/// How an address answered in a search.
#[derive(Debug)]
enum Answer {
    Found(Box<[u8; INFO_LEN]>),
    /// Not Corsair's signature: tried again only while the memory table says
    /// sticks are missing (a transfer another program spoiled can read wrong
    /// values; the tries are reads only).
    Other,
    /// Nothing answered (an I/O error, as a missing device gives): tried again
    /// only while the memory table says sticks are missing.
    Silent,
    /// The bus was busy: the SMBus mutex wasn't had in time. Tried again.
    Busy,
    /// Corsair's signature, but the information block failed: tried again.
    Failed(DeviceError),
}

impl Answer {
    /// One word for the log.
    fn word(&self) -> &'static str {
        match self {
            Answer::Found(_) => "found",
            Answer::Other => "other",
            Answer::Silent => "silent",
            Answer::Busy => "busy",
            Answer::Failed(_) => "failed",
        }
    }
}

/// What a search at some addresses found, by address.
struct Search {
    answers: Vec<(u8, Answer)>,
}

impl Search {
    fn found(&self) -> usize {
        self.answers.iter().filter(|(_, a)| matches!(a, Answer::Found(_))).count()
    }
}

/// One try at `addr`: the signature, then the information block.
fn try_address(bus: &SharedBus, addr: u8) -> Answer {
    match probe(bus, addr) {
        Probe::Other => Answer::Other,
        Probe::Silent(DeviceError::Timeout) => Answer::Busy,
        Probe::Silent(_) => Answer::Silent,
        Probe::Corsair => match read_info(bus, addr) {
            Ok(raw) => Answer::Found(Box::new(raw)),
            Err(DeviceError::Timeout) => Answer::Busy,
            Err(e) => Answer::Failed(e),
        },
    }
}

/// Looks at each of `addrs`, then, in up to three more rounds with a pause before
/// each, again at those that may hold a stick: where the bus was busy, where a
/// stick's information block failed, and, while fewer than `want` sticks
/// answered, where nothing answered or something else did. No round starts once
/// [`RETRY_BUDGET`] has passed, nor once the bus stopped working.
fn search(bus: &SharedBus, addrs: &[u8], pace: Pace, want: usize) -> Search {
    let mut out = Search { answers: Vec::new() };
    for &addr in addrs {
        out.answers.push((addr, try_address(bus, addr)));
        if !pace.gap.is_zero() {
            std::thread::sleep(pace.gap);
        }
    }
    let deadline = Instant::now() + RETRY_BUDGET;
    for wait in pace.rounds {
        let short = out.found() < want;
        let again: Vec<usize> = (0..out.answers.len())
            .filter(|&i| match &out.answers[i].1 {
                Answer::Busy | Answer::Failed(_) => true,
                Answer::Silent | Answer::Other => short,
                Answer::Found(_) => false,
            })
            .collect();
        if again.is_empty() || Instant::now() >= deadline || bus.is_dead() {
            break;
        }
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        for i in again {
            let addr = out.answers[i].0;
            let answer = try_address(bus, addr);
            if matches!(answer, Answer::Found(_)) {
                tracing::info!("{}: the Corsair stick at 0x{addr:02X} answered on a further try", bus.label());
            }
            out.answers[i].1 = answer;
        }
    }
    let said: Vec<String> = out.answers.iter().map(|(addr, a)| format!("0x{addr:02X} {}", a.word())).collect();
    tracing::info!("{}: Corsair RAM search (want {want}): {}", bus.label(), said.join(", "));
    out
}

/// What [`detect`] found.
pub struct Found {
    pub sticks: Vec<CorsairDram>,
    /// Fewer sticks answered than the memory table lists: where to look again.
    pub missing: Option<Missing>,
}

/// Probes every address in [`addresses`] and opens each identified stick,
/// trying again where a stick may be (see [`search`]): `expected` is what the
/// firmware's memory table lists, when it could be read. Sticks that answer but
/// can't be driven, and sticks the table lists that didn't answer, are explained
/// in `notes`.
pub fn detect(bus: &SharedBus, bus_key: &str, notes: &mut Vec<String>, expected: Option<&Expected>) -> Found {
    detect_paced(bus, bus_key, notes, Pace::NORMAL, expected)
}

pub(crate) fn detect_paced(
    bus: &SharedBus,
    bus_key: &str,
    notes: &mut Vec<String>,
    pace: Pace,
    expected: Option<&Expected>,
) -> Found {
    let all: Vec<u8> = addresses().collect();
    let want = expected.map_or(0, Expected::count);
    let found = search(bus, &all, pace, want);
    let mut sticks = Vec::new();
    // Every address a Corsair stick answered at, those Candela can't drive
    // (an unknown product, an old protocol) too: such a stick is there, not
    // missing, and looking again would find it again each time.
    let mut answered = Vec::new();
    for (addr, answer) in found.answers {
        let at = format!("{}, address 0x{addr:02X}", bus.label());
        match answer {
            Answer::Found(raw) => {
                answered.push(addr);
                match open(bus.clone(), bus_key, addr, &raw) {
                    Ok(dev) => sticks.push(dev),
                    Err(note) => notes.push(note),
                }
            }
            Answer::Failed(e) => notes.push(format!(
                "Corsair RAM lighting at {at}: {e}; not driving it. Another program may be using the memory bus."
            )),
            Answer::Busy => notes.push(format!(
                "Corsair RAM lighting: {at} couldn't be checked, another program kept the memory bus busy"
            )),
            Answer::Other | Answer::Silent => {}
        }
    }
    let missing = (answered.len() < want).then(|| {
        let at: Vec<String> = answered.iter().map(|a| format!("0x{a:02X}")).collect();
        let slots = expected.map(|e| e.slots.join(", ")).unwrap_or_default();
        notes.push(format!(
            "Corsair RAM lighting: the firmware lists {want} Corsair DDR5 sticks ({slots}), but {} answered{} on {}. \
             Another program may be using the memory bus (iCUE, OpenRGB, a sensor tool). Candela looks again in a while.",
            answered.len(),
            if at.is_empty() { String::new() } else { format!(" (at {})", at.join(", ")) },
            bus.label(),
        ));
        Missing {
            bus: bus.clone(),
            found: answered,
            want,
        }
    });
    Found { sticks, missing }
}

/// Corsair sticks the memory table lists that didn't answer at detection: the
/// bus to look again on, and the sticks found then. Keeps the bus open while kept.
#[derive(Clone)]
pub struct Missing {
    bus: SharedBus,
    /// The addresses Corsair sticks answered at, those Candela can't drive too.
    pub found: Vec<u8>,
    /// How many the memory table lists.
    pub want: usize,
}

impl Missing {
    /// `want` sticks should be on `bus` (a handle for [`addresses`]); those at
    /// `found` answered.
    pub fn new(bus: SharedBus, found: Vec<u8>, want: usize) -> Self {
        Self { bus, found, want }
    }

    /// Looks again where no stick answered (with the same tries as detection), and
    /// returns the addresses of the sticks that answer now. Touches only addresses
    /// no stick of Candela's is at, so the sticks that run go on undisturbed.
    pub fn look(&self) -> Vec<u8> {
        self.look_paced(Pace::NORMAL)
    }

    pub(crate) fn look_paced(&self, pace: Pace) -> Vec<u8> {
        let addrs: Vec<u8> = addresses().filter(|a| !self.found.contains(a)).collect();
        let want = self.want.saturating_sub(self.found.len());
        search(&self.bus, &addrs, pace, want)
            .answers
            .into_iter()
            .filter(|(_, a)| matches!(a, Answer::Found(_)))
            .map(|(addr, _)| addr)
            .collect()
    }

    /// The bus it looks on.
    pub fn label(&self) -> &str {
        self.bus.label()
    }
}

/// Detection on the memory bus for the platform code (`bus`: a handle for
/// [`addresses`]): the sticks as one device ([`CorsairMemory`]), with what the
/// firmware's memory table (`table`, raw) says should be there, and the notes.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub(crate) fn detect_kit(bus: &SharedBus, bus_key: &str, table: Option<&[u8]>, out: &mut crate::Detected) {
    if table.is_some_and(ddr4_board) {
        out.notes.push(
            "Corsair DDR5 memory: this board has DDR4 sticks, so nothing was probed. Corsair's DDR4 sticks \
             have a switch of their own in the module for other memory sticks."
                .into(),
        );
        out.corsair_looked = true;
        return;
    }
    if let Some(why) = not_this_board(table) {
        out.notes.push(format!("Corsair DDR5 memory: nothing was probed: {why}."));
        out.corsair_looked = true;
        return;
    }
    let expected = table.map(expected_sticks).filter(|e| e.count() > 0);
    let found = detect(bus, bus_key, &mut out.notes, expected.as_ref());
    if found.sticks.is_empty() && found.missing.is_none() {
        out.notes.push(format!("no Corsair DDR5 lighting controller answered at 0x18-0x1F on {}", bus.label()));
    }
    out.corsair_looked = true;
    out.corsair_missing = found.missing;
    // Every stick on the bus is one device (see `CorsairMemory`).
    if !found.sticks.is_empty() {
        out.devices.push(Box::new(CorsairMemory::new(found.sticks, bus_key)));
    }
}

fn open(bus: SharedBus, bus_key: &str, addr: u8, raw: &[u8; INFO_LEN]) -> Result<CorsairDram, String> {
    let at = format!("{}, address 0x{addr:02X}", bus.label());
    let info = parse_info(raw);
    tracing::info!(
        "Corsair RAM controller at {at}: vid {:04X} pid {:04X} firmware {} protocol {}",
        info.vid,
        info.pid,
        info.firmware,
        info.protocol
    );
    let Some(model) = MODELS.iter().find(|m| m.pids.contains(&info.pid)) else {
        return Err(format!(
            "Corsair RAM lighting at {at}: unknown product id 0x{:04X} (firmware {}); not driving it",
            info.pid, info.firmware
        ));
    };
    if info.protocol < MIN_DIRECT_PROTOCOL {
        return Err(format!(
            "{} at {at}: protocol version {} has no direct mode (4 or newer needed)",
            model.name, info.protocol
        ));
    }
    Ok(CorsairDram::new(bus, bus_key, addr, model, &info))
}

/// One Corsair DDR5 stick.
pub struct CorsairDram {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    bus: SharedBus,
    addr: u8,
    model: &'static DramModel,
    led_count: usize,
    reverse: bool,
    /// Dominator Titanium: the light bar (fitted, orientation) and its drawing.
    titanium: Option<(DominatorTitanium, BuiltModel)>,
    /// Left to another program (the `lit_by` option): it gets no frames.
    left: bool,
}

/// Whether `model` is the Dominator Titanium.
fn is_titanium(model: &DramModel) -> bool {
    model.disputed_led_count
}

impl CorsairDram {
    fn new(
        bus: SharedBus,
        bus_key: &str,
        addr: u8,
        model: &'static DramModel,
        info: &ControllerInfo,
    ) -> Self {
        let mut dev = Self {
            info: DeviceInfo {
                id: format!("{DRIVER}:{bus_key}:{addr:02x}"),
                name: format!("{} (0x{addr:02X})", model.name),
                vendor: "Corsair".into(),
                kind: DeviceKind::Memory,
                driver: DRIVER.into(),
                location: format!("{}, address 0x{addr:02X}", bus.label()),
                serial: None,
                firmware: Some(info.firmware.clone()),
                product: is_titanium(model).then(|| DOMINATOR_TITANIUM.to_string()),
            },
            zones: Vec::new(),
            bus,
            addr,
            model,
            led_count: model.leds,
            reverse: model.reverse,
            titanium: None,
            left: false,
        };
        if is_titanium(model) {
            let bar = DominatorTitanium {
                leds: model.leds,
                fitted: true,
                reverse: model.reverse,
            };
            let built = bar.model();
            dev.titanium = Some((bar, built));
        }
        dev.rebuild_zones();
        dev
    }

    fn rebuild_zones(&mut self) {
        match &mut self.titanium {
            Some((bar, built)) => {
                bar.leds = self.led_count;
                *built = bar.model();
                self.zones = built.zones.clone();
            }
            None => self.zones = vec![ZoneInfo::new("Stick", self.led_count, ZoneLayout::Linear)],
        }
        if self.left {
            for z in &mut self.zones {
                z.led_count = 0;
                z.led_names.clear();
            }
        }
    }

    /// LEDs in every frame: none without a light bar, nor when it is left to
    /// another program.
    fn frame_leds(&self) -> usize {
        match &self.titanium {
            _ if self.left => 0,
            Some((bar, _)) if !bar.fitted => 0,
            _ => self.led_count,
        }
    }

    /// LED 1 is at the far end.
    fn reversed(&self) -> bool {
        self.titanium.as_ref().map_or(self.reverse, |(bar, _)| bar.reverse)
    }
}

impl Device for CorsairDram {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn lost_because(&self) -> Option<String> {
        self.bus.lost_because()
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        self.titanium.as_ref().map(|(_, built)| built.drawing.clone())
    }

    fn capabilities(&self) -> Capabilities {
        let caps = Capabilities::live(max_fps(self.led_count))
            .with_note("Experimental: not yet tested on real hardware.")
            .with_note(
                "Shares the chipset SMBus with sensor tools (HWiNFO, AIDA64, LibreHardwareMonitor) \
                 through the global SMBus mutex. Close iCUE, OpenRGB and SignalRGB first.",
            )
            .with_note(
                "The controller cannot resume its stored effect without a flash write, so stopping \
                 leaves the last colours; the stored effect returns after a power cycle.",
            );
        let caps = match &self.titanium {
            _ if self.left => caps.with_note("Left to another program: Candela sends this stick nothing."),
            Some((bar, _)) if !bar.fitted => {
                caps.with_note("No light bar fitted (finned top): Candela sends this stick nothing.")
            }
            _ => caps,
        };
        if self.model.disputed_led_count {
            caps.with_note(
                "If the stick stays dark, try the other LED count (11 or 12) in the device options.",
            )
        } else {
            caps
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        // Frames take effect directly; there is no mode to switch.
        Ok(())
    }

    /// Every frame goes out whole, but the SMBus is slow and the sensors read it
    /// too: a still frame goes out again a second after the last change, then
    /// every 30 s.
    fn resend(&self) -> Resend {
        Resend::SLOW
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let leds = self.frame_leds();
        if colors.len() != leds {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours for {leds} LEDs",
                colors.len(),
            )));
        }
        if leds == 0 {
            return Ok(()); // No light bar: nothing to light.
        }
        // Both blocks in one sequence (one hold of the SMBus mutex): another
        // program's frame can't come between them.
        let packet = frame_packet(colors, self.reversed());
        for reply in self.bus.execute_all(frame_ops(self.addr, &packet))? {
            reply.into_done()?;
        }
        Ok(())
    }

    fn options(&self) -> Vec<DeviceOption> {
        let count = DeviceOption::number(
            OPT_LED_COUNT,
            "LED count",
            self.model.led_count_help,
            (1.0, MAX_LEDS as f64, 1.0),
            "LEDs",
            self.led_count as f64,
            self.model.leds as f64,
        );
        let lit_by = DeviceOption::choice(
            OPT_LIT_BY,
            "Lit by",
            LIT_BY_HELP,
            &[LIT_BY_CANDELA, LIT_BY_OTHER],
            if self.left { LIT_BY_OTHER } else { LIT_BY_CANDELA },
            LIT_BY_CANDELA,
        )
        .in_group(candela_core::OPTION_GROUP_USE);
        if let Some((bar, _)) = &self.titanium {
            let mut options = vec![count];
            options.extend(bar.options());
            options.push(lit_by);
            return options;
        }
        vec![
            count,
            DeviceOption::boolean(
                OPT_REVERSE,
                "Reverse LED order",
                REVERSE_HELP,
                self.reverse,
                self.model.reverse,
            ),
            lit_by,
        ]
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        if let Some((bar, _)) = &mut self.titanium
            && [dominator_titanium::OPT_FITTED, dominator_titanium::OPT_REVERSE].contains(&key)
        {
            bar.set_option(key, value)?;
            self.rebuild_zones();
            return Ok(());
        }
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        match key {
            OPT_LED_COUNT => {
                let leds = value
                    .as_f64()
                    .map_or(self.model.leds, |v| v.round() as usize)
                    .clamp(1, MAX_LEDS);
                if leds != self.led_count {
                    self.led_count = leds;
                    self.rebuild_zones();
                }
            }
            OPT_REVERSE => self.reverse = value.as_bool().unwrap_or(self.model.reverse),
            OPT_LIT_BY => {
                let left = value.as_str() == Some(LIT_BY_OTHER);
                if left != self.left {
                    self.left = left;
                    self.rebuild_zones();
                }
            }
            _ => return Err(DeviceError::Unsupported(format!("no option {key}"))),
        }
        Ok(())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // Deliberately nothing: the only way back to the stored effect is a
        // committed effect configuration (register 0x82), which writes flash.
        Ok(())
    }
}

/// Every Corsair DDR5 stick on the board's SMBus segments as one device (see the
/// module docs).
pub struct CorsairMemory {
    info: DeviceInfo,
    sticks: Vec<CorsairDram>,
    /// Each stick's id (`"s19"`; `"b1s19"` on a second segment): the prefix of its
    /// option keys and its key in the slots setup.
    ids: Vec<String>,
    layout: SlotLayout,
    model: BuiltModel,
    /// For the debug log's rate line: frames and sticks written, the time that
    /// took, and since when.
    pace: (u32, u32, std::time::Duration, std::time::Instant),
}

/// Separates a stick's prefix from an option's own key: `s19_reverse`.
const STICK_KEY: char = '_';

impl CorsairMemory {
    /// The sticks found on the bus `bus_key`, in address order, as one device.
    pub fn new(sticks: Vec<CorsairDram>, bus_key: &str) -> Self {
        Self::from_segments(vec![(bus_key.to_string(), sticks)])
    }

    /// The sticks of several SMBus segments (a board with more than eight slots
    /// spreads them over segments: one segment has room for eight, 0x18 to 0x1F),
    /// as one device named after the first segment. Sticks keep their segment
    /// order, then their address order.
    pub fn from_segments(segments: Vec<(String, Vec<CorsairDram>)>) -> Self {
        let id = segments.first().map_or_else(|| "none".to_string(), |(key, _)| key.clone());
        let mut sticks = Vec::new();
        let mut ids = Vec::new();
        let mut locations: Vec<String> = Vec::new();
        for (seg, (_, mut found)) in segments.into_iter().enumerate() {
            found.sort_by_key(|s| s.addr);
            if let Some(first) = found.first() {
                locations.push(first.bus.label().to_string());
            }
            for s in found {
                ids.push(if seg == 0 { format!("s{:02x}", s.addr) } else { format!("b{seg}s{:02x}", s.addr) });
                sticks.push(s);
            }
        }
        let models: Vec<&str> = sticks.iter().map(|s| s.model.name).collect();
        let name = match models.first() {
            Some(first) if models.iter().all(|m| m == first) => (*first).to_string(),
            _ => "Corsair DDR5 memory".to_string(),
        };
        let firmware = sticks.first().and_then(|s| s.info.firmware.clone());
        let layout = SlotLayout::default_for(sticks.len());
        let mut kit = Self {
            info: DeviceInfo {
                id: format!("{DRIVER}:{id}"),
                name,
                vendor: "Corsair".into(),
                kind: DeviceKind::Memory,
                driver: DRIVER.into(),
                location: locations.join(", "),
                serial: None,
                firmware,
                product: Some(MEMORY.to_string()),
            },
            sticks,
            ids,
            layout,
            model: MemoryKit::default().model(),
            pace: (0, 0, std::time::Duration::ZERO, std::time::Instant::now()),
        };
        kit.rebuild();
        kit
    }

    /// Stick `i`'s name: "Stick 1 (0x19)", or "Stick 9 (bus 2, 0x18)" on a second
    /// segment.
    fn stick_name(&self, i: usize) -> String {
        let addr = self.sticks[i].addr;
        match self.ids[i].strip_prefix('b').and_then(|r| r.split_once('s')).and_then(|(b, _)| b.parse::<usize>().ok()) {
            Some(seg) => format!("Stick {} (bus {}, 0x{addr:02X})", i + 1, seg + 1),
            None => format!("Stick {} (0x{addr:02X})", i + 1),
        }
    }

    fn kit(&self) -> MemoryKit {
        let sticks = (0..self.sticks.len())
            .map(|i| {
                let s = &self.sticks[i];
                let stick = match &s.titanium {
                    Some((bar, _)) => Stick::Titanium(bar.clone()),
                    None => Stick::Plain { leds: s.led_count },
                };
                KitStick { id: self.ids[i].clone(), name: self.stick_name(i), stick, left: s.left }
            })
            .collect();
        MemoryKit { sticks, layout: self.layout.clone() }
    }

    fn rebuild(&mut self) {
        self.model = self.kit().model();
    }

    /// An option key's stick and the stick's own key.
    fn split_key<'a>(&self, key: &'a str) -> Option<(usize, &'a str)> {
        let (prefix, own) = key.split_once(STICK_KEY)?;
        self.ids.iter().position(|id| id == prefix).map(|i| (i, own))
    }
}

impl CorsairMemory {
    /// Sends every stick its part of `colors`, in slot order; before each stick
    /// after the first, `fresher` may give the lighting as it stands by then.
    /// Every stick gets its part even when another fails; the first error is
    /// reported. Every 10 s a debug line says how long a stick's frame takes.
    fn write_sticks(&mut self, colors: &[Rgb], fresher: &mut dyn FnMut() -> Option<Vec<Rgb>>) -> DeviceResult<()> {
        let total: usize = self.sticks.iter().map(CorsairDram::frame_leds).sum();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!("frame has {} colours for {total} LEDs", colors.len())));
        }
        let began = std::time::Instant::now();
        // The zones, and so the colours, follow the slots.
        let mut newer: Option<Vec<Rgb>> = None;
        let mut offset = 0;
        let mut written = 0u32;
        let mut first_error = None;
        for i in self.layout.order() {
            let len = self.sticks[i].frame_leds();
            if len > 0
                && written > 0
                && let Some(f) = fresher().filter(|f| f.len() == total)
            {
                newer = Some(f);
            }
            let mine = &newer.as_deref().unwrap_or(colors)[offset..offset + len];
            offset += len;
            if let Err(e) = self.sticks[i].write_frame(mine) {
                first_error.get_or_insert(e);
            }
            written += u32::from(len > 0);
        }
        let (frames, sticks, time, since) = &mut self.pace;
        *frames += 1;
        *sticks += written;
        *time += began.elapsed();
        let over = since.elapsed();
        if over >= std::time::Duration::from_secs(10) {
            tracing::debug!(
                "{}: {:.1} frames a second over {:.0} s; a stick's frame takes {:.1} ms on average, a whole frame {:.1} ms",
                self.info.name,
                f64::from(*frames) / over.as_secs_f64(),
                over.as_secs_f64(),
                time.as_secs_f64() * 1000.0 / f64::from((*sticks).max(1)),
                time.as_secs_f64() * 1000.0 / f64::from((*frames).max(1)),
            );
            self.pace = (0, 0, std::time::Duration::ZERO, std::time::Instant::now());
        }
        first_error.map_or(Ok(()), Err)
    }
}

impl Device for CorsairMemory {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn lost_because(&self) -> Option<String> {
        self.sticks.iter().find_map(Device::lost_because)
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.model.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        Some(self.model.drawing.clone())
    }

    fn capabilities(&self) -> Capabilities {
        // Every stick gets its frame in turn: the slowest sets the pace.
        let fps = self
            .sticks
            .iter()
            .map(|s| max_fps(s.led_count))
            .fold(f32::INFINITY, f32::min);
        let mut caps = Capabilities::live(if fps.is_finite() { fps } else { 10.0 });
        let mut seen: Vec<String> = Vec::new();
        for (i, s) in self.sticks.iter().enumerate() {
            for note in s.capabilities().notes {
                let stick_specific = note.contains("this stick") || note.contains("the other LED count");
                let note = if stick_specific { format!("{}: {note}", self.stick_name(i)) } else { note };
                if !seen.contains(&note) {
                    seen.push(note.clone());
                    caps = caps.with_note(note);
                }
            }
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.sticks.iter_mut().try_for_each(|s| s.start())
    }

    fn resend(&self) -> Resend {
        Resend::SLOW
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.write_sticks(colors, &mut || None)
    }

    /// The sticks get their frames one after another on a slow bus: each stick
    /// after the first is sent the lighting as it stands when its turn comes, so
    /// the last one doesn't show an older moment than the first.
    fn write_frame_fresh(
        &mut self,
        colors: &[Rgb],
        fresher: &mut dyn FnMut() -> Option<Vec<Rgb>>,
    ) -> DeviceResult<()> {
        self.write_sticks(colors, fresher)
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut out = Vec::new();
        for (i, s) in self.sticks.iter().enumerate() {
            let name = self.stick_name(i);
            for mut o in s.options() {
                o.key = format!("{}{STICK_KEY}{}", self.ids[i], o.key);
                o.label = format!("{name}: {}", o.label);
                out.push(o);
            }
        }
        out
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let (i, own) = self
            .split_key(key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        self.sticks[i].set_option(own, value)?;
        self.rebuild();
        Ok(())
    }

    fn setup(&self) -> Option<Setup> {
        self.kit().setup()
    }

    fn set_setup(&mut self, value: &Value) -> DeviceResult<()> {
        self.layout = SlotLayout::parse(value, &self.ids).map_err(DeviceError::Unsupported)?;
        self.rebuild();
        Ok(())
    }

    fn sleep_lighting(&self) -> candela_core::SleepLighting {
        // Off and dimmed are direct colours, which the sticks keep while they have
        // power (also while the PC sleeps); their own effects need register 0x82.
        candela_core::SleepLighting::off_and_dim().with_note(candela_core::sleep::NOTE_OWN_EFFECTS_NEED_FLASH)
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.sticks.iter_mut().try_for_each(|s| s.stop())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::Reply;
    use crate::mock::{MockBus, SimCorsairDram, smbios_table};
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const TITANIUM: u16 = 0x0810;

    /// Detection without pauses and without a memory table.
    fn detect_with_gap(bus: &SharedBus, bus_key: &str, notes: &mut Vec<String>, _gap: Duration) -> Vec<CorsairDram> {
        detect_paced(bus, bus_key, notes, Pace::NONE, None).sticks
    }

    /// A memory table listing Corsair DDR5 sticks in these slots.
    fn corsair_table(slots: &[&str]) -> Vec<u8> {
        let sticks: Vec<(&str, u8, &str, [u8; 2])> =
            slots.iter().map(|s| (*s, 0x22, "Corsair", [0x02, 0x9E])).collect();
        smbios_table(&sticks)
    }

    /// Four Dominator Titanium sticks, at 0x19, 0x1B, 0x1D and 0x1F.
    fn four_sticks() -> (MockBus, SharedBus, Vec<SimCorsairDram>) {
        let sims: Vec<SimCorsairDram> = (0..4).map(|_| SimCorsairDram::new(TITANIUM, 4)).collect();
        let at: Vec<(u8, SimCorsairDram)> = [0x19, 0x1B, 0x1D, 0x1F].into_iter().zip(sims.iter().cloned()).collect();
        let (mock, bus) = chipset(&at);
        (mock, bus, sims)
    }

    /// A hook under which address `addr` doesn't answer its first `n` probes.
    fn silent_at_first(mock: &MockBus, addr: u8, n: usize, error: fn() -> DeviceError) -> Arc<AtomicUsize> {
        let tries = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&tries);
        mock.set_hook(move |op| {
            if *op == (Op::ReadByteData { addr, cmd: 0x43 }) && seen.fetch_add(1, Ordering::SeqCst) < n {
                return Some(Err(error()));
            }
            None
        });
        tries
    }

    /// Bitwise reference CRC written independently of [`crc8`]: long division of
    /// the message by x^8 + x^2 + x + 1.
    fn reference_crc(data: &[u8]) -> u8 {
        const POLY_AT_TOP: u16 = 0x0107 << 7;
        let mut reg: u16 = 0;
        for &b in data {
            reg ^= u16::from(b) << 8;
            for _ in 0..8 {
                reg = if reg & 0x8000 != 0 {
                    (reg ^ POLY_AT_TOP) << 1
                } else {
                    reg << 1
                };
            }
        }
        (reg >> 8) as u8
    }

    fn chipset(sticks: &[(u8, SimCorsairDram)]) -> (MockBus, SharedBus) {
        let mock = MockBus::new("PawnIO SMBus PIIX4 port 0");
        for (addr, sim) in sticks {
            mock.attach(*addr, sim.clone());
        }
        let allowed: Vec<u8> = addresses().collect();
        let bus = SharedBus::spawn_memory(Box::new(mock.clone()), &allowed).unwrap();
        (mock, bus)
    }

    fn info_read(addr: u8) -> Vec<Op> {
        let mut ops = vec![
            Op::ReadByteData { addr, cmd: 0x43 },
            Op::ReadByteData { addr, cmd: 0x44 },
            Op::WriteByteData {
                addr,
                cmd: 0x61,
                value: 0,
            },
            Op::WriteByteData {
                addr,
                cmd: 0x21,
                value: 0,
            },
        ];
        ops.extend((0..32).map(|_| Op::ReadByteData { addr, cmd: 0x40 }));
        ops.push(Op::ReadByteData { addr, cmd: 0x42 });
        ops
    }

    #[test]
    fn crc8_matches_the_standard_check_value() {
        // CRC-8/SMBUS check value.
        assert_eq!(crc8(b"123456789"), 0xF4);
        assert_eq!(reference_crc(b"123456789"), 0xF4);
        assert_eq!(crc8(&[]), 0);
        assert_eq!(crc8(&[0x01]), 0x07);
        for data in [&[0x0Bu8, 0, 0][..], &[0xFF; 38], b"Candela"] {
            assert_eq!(crc8(data), reference_crc(data));
        }
    }

    #[test]
    fn detection_reads_signature_then_info_and_touches_nothing_else() {
        let a = SimCorsairDram::new(TITANIUM, 4);
        let b = SimCorsairDram::new(0x0800, 4);
        let (mock, bus) = chipset(&[(0x19, a), (0x1B, b)]);
        let mut notes = Vec::new();
        let found = detect_with_gap(&bus, "piix4-0", &mut notes, Duration::ZERO);
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(found.len(), 2);

        let mut expected = vec![Op::ReadByteData {
            addr: 0x18,
            cmd: 0x43,
        }];
        expected.extend(info_read(0x19));
        expected.push(Op::ReadByteData {
            addr: 0x1A,
            cmd: 0x43,
        });
        expected.extend(info_read(0x1B));
        expected.extend((0x1C..=0x1F).map(|addr| Op::ReadByteData { addr, cmd: 0x43 }));
        let log = mock.log();
        assert_eq!(log, expected);
        assert!(log.iter().all(|op| (0x18..=0x1F).contains(&op.addr())));
        // The information block is one hold of the bus: select, rewind, 32 reads
        // and the checksum.
        let info_holds: Vec<Vec<Op>> = mock.holds().into_iter().filter(|h| h.len() > 1).collect();
        assert_eq!(info_holds, [info_read(0x19)[2..].to_vec(), info_read(0x1B)[2..].to_vec()]);
        assert!(
            !log.iter()
                .any(|op| matches!(op, Op::WriteByteData { cmd: 0x82, .. }))
        );

        let dev = &found[0];
        assert_eq!(dev.info().id, "corsair_dram:piix4-0:19");
        assert_eq!(
            dev.info().name,
            "Corsair Dominator Titanium RGB DDR5 (0x19)"
        );
        assert_eq!(dev.info().kind, DeviceKind::Memory);
        assert_eq!(dev.info().firmware.as_deref(), Some("1.0.18"));
        assert_eq!(
            dev.info().location,
            "PawnIO SMBus PIIX4 port 0, address 0x19"
        );
        assert_eq!(dev.total_leds(), 11);
        assert_eq!(found[1].info().id, "corsair_dram:piix4-0:1b");
    }

    /// 0x18 to 0x1F are the thermal sensors of DDR4 sticks, Corsair's included.
    #[test]
    fn nothing_is_probed_on_a_ddr4_board() {
        let (mock, bus) = chipset(&[(0x19, SimCorsairDram::new(TITANIUM, 4))]);
        let mut out = crate::Detected::default();
        let table = smbios_table(&[("DIMM_A2", 0x1A, "Corsair", [0x02, 0x9E])]);
        detect_kit(&bus, "piix4-0", Some(&table), &mut out);
        assert!(mock.log().is_empty());
        assert!(out.devices.is_empty() && out.corsair_looked && out.corsair_missing.is_none());
        assert!(out.notes[0].contains("DDR4"), "{:?}", out.notes);
    }

    /// Only a board known to hold DDR5 everywhere, with a Corsair stick among the
    /// makers the memory table names (dram-lighting.md, section 14, question 34):
    /// "not all DDR4" or no table at all isn't enough.
    #[test]
    fn nothing_is_probed_unless_the_memory_table_says_ddr5_everywhere_and_names_corsair() {
        let gskill = |kind| ("DIMM_A2", kind, "G Skill Intl", [0x04, 0xCD], "F5-6000J3038F16G");
        let corsair = |kind| ("DIMM_B2", kind, "Corsair", [0x02, 0x9E], "CMP32GX5M2X6600C32");
        let other = |kind| ("DIMM_B2", kind, "Kingston", [0x01, 0x98], "KF560C36-16");
        let cases: [(Option<Vec<u8>>, &str); 5] = [
            (None, "couldn't be read"),
            (Some(crate::mock::smbios_table_with_parts(&[])), "lists no sticks"),
            (Some(crate::mock::smbios_table_with_parts(&[corsair(0x22), corsair(0x1A)])), "DDR5 for every stick"),
            (Some(crate::mock::smbios_table_with_parts(&[corsair(0x22), corsair(0x02)])), "DDR5 for every stick"),
            (Some(crate::mock::smbios_table_with_parts(&[gskill(0x22), other(0x22)])), "names no Corsair stick"),
        ];
        for (table, why) in cases {
            let (mock, bus) = chipset(&[(0x19, SimCorsairDram::new(TITANIUM, 4))]);
            let mut out = crate::Detected::default();
            detect_kit(&bus, "piix4-0", table.as_deref(), &mut out);
            assert!(mock.log().is_empty(), "{why}: {:?}", mock.log());
            assert!(out.devices.is_empty() && out.corsair_looked && out.corsair_missing.is_none());
            assert!(out.notes.iter().any(|n| n.contains("nothing was probed") && n.contains(why)), "{why}: {:?}", out.notes);
        }
        // DDR5 everywhere, a Corsair stick among them: the search runs.
        let table = crate::mock::smbios_table_with_parts(&[gskill(0x22), corsair(0x22)]);
        let (mock, bus) = chipset(&[(0x19, SimCorsairDram::new(TITANIUM, 4))]);
        let mut out = crate::Detected::default();
        detect_kit(&bus, "piix4-0", Some(&table), &mut out);
        assert!(!mock.log().is_empty());
        assert_eq!(out.devices.len(), 1, "{:?}", out.notes);
    }

    #[test]
    fn a_wrong_signature_stops_before_any_write() {
        let other = SimCorsairDram::new(TITANIUM, 4);
        other.state().signature = (0x55, 0x04);
        let half = SimCorsairDram::new(TITANIUM, 4);
        half.state().signature = (0x1B, 0x02);
        let (mock, bus) = chipset(&[(0x18, other), (0x19, half)]);
        let mut notes = Vec::new();
        assert!(detect_with_gap(&bus, "k", &mut notes, Duration::ZERO).is_empty());
        let log = mock.log();
        assert!(log.iter().all(|op| !op.is_write()), "{log:?}");
        assert_eq!(
            log[0],
            Op::ReadByteData {
                addr: 0x18,
                cmd: 0x43
            }
        );
        assert_eq!(
            log[1],
            Op::ReadByteData {
                addr: 0x19,
                cmd: 0x43
            }
        );
        assert_eq!(
            log[2],
            Op::ReadByteData {
                addr: 0x19,
                cmd: 0x44
            }
        );
    }

    #[test]
    fn the_information_block_is_tried_at_most_four_times() {
        let bad = SimCorsairDram::new(TITANIUM, 4);
        bad.state().bad_checksum = Some(0x00);
        let (mock, bus) = chipset(&[(0x18, bad.clone())]);
        let mut notes = Vec::new();
        assert!(detect_with_gap(&bus, "k", &mut notes, Duration::ZERO).is_empty());
        let selects = mock
            .log()
            .iter()
            .filter(|op| matches!(op, Op::WriteByteData { cmd: 0x61, .. }))
            .count();
        assert_eq!(selects, 4, "the first try and three more rounds");
        assert!(notes[0].contains("Another program may be using the memory bus"), "{notes:?}");

        // A glitch on the first read only: the retry succeeds.
        let flaky = SimCorsairDram::new(TITANIUM, 4);
        flaky.state().bad_checksum = Some(0x00);
        let (mock, bus) = chipset(&[(0x18, flaky.clone())]);
        let sim = flaky.clone();
        mock.set_hook(move |op| {
            if matches!(op, Op::ReadByteData { cmd: 0x42, .. }) {
                // Fix the device after its first checksum read.
                let mut s = sim.state();
                if s.bad_checksum.take().is_some() {
                    return Some(Ok(crate::bus::Reply::Byte(0x00)));
                }
            }
            None
        });
        let mut notes = Vec::new();
        assert_eq!(
            detect_with_gap(&bus, "k", &mut notes, Duration::ZERO).len(),
            1
        );
        assert!(notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn refuses_bad_checksums_unknown_products_and_old_protocols() {
        let bad = SimCorsairDram::new(TITANIUM, 4);
        bad.state().bad_checksum = Some(0x00);
        let unknown = SimCorsairDram::new(0x0100, 4);
        let old = SimCorsairDram::new(TITANIUM, 3);
        let (mock, bus) = chipset(&[(0x18, bad), (0x19, unknown), (0x1A, old)]);
        let mut notes = Vec::new();
        assert!(detect_with_gap(&bus, "k", &mut notes, Duration::ZERO).is_empty());
        assert_eq!(notes.len(), 3, "{notes:?}");
        assert!(notes[0].contains("checksum"), "{}", notes[0]);
        assert!(notes[1].contains("0x0100"), "{}", notes[1]);
        assert!(notes[2].contains("protocol version 3"), "{}", notes[2]);
        // No frame was ever sent.
        assert!(
            !mock
                .log()
                .iter()
                .any(|op| matches!(op, Op::WriteBlockData { .. }))
        );
    }

    fn one_stick(pid: u16) -> (MockBus, SimCorsairDram, CorsairDram) {
        let sim = SimCorsairDram::new(pid, 4);
        let (mock, bus) = chipset(&[(0x19, sim.clone())]);
        let mut notes = Vec::new();
        let dev = detect_with_gap(&bus, "piix4-0", &mut notes, Duration::ZERO)
            .pop()
            .unwrap();
        mock.take_log();
        (mock, sim, dev)
    }

    #[test]
    fn titanium_frame_is_11_leds_reversed_in_two_blocks() {
        let (mock, sim, mut dev) = one_stick(TITANIUM);
        dev.start().unwrap();
        assert!(mock.log().is_empty(), "start sends nothing");
        let colors: Vec<Rgb> = (0..11u8).map(|i| Rgb::new(i, 0x10 + i, 0x20 + i)).collect();
        dev.write_frame(&colors).unwrap();

        let mut packet = vec![0x0B];
        for i in (0..11u8).rev() {
            packet.extend([i, 0x10 + i, 0x20 + i]);
        }
        packet.push(reference_crc(&packet));
        assert_eq!(packet.len(), 35);
        assert_eq!(
            mock.log(),
            vec![
                Op::WriteBlockData {
                    addr: 0x19,
                    cmd: 0x31,
                    data: packet[..32].to_vec()
                },
                Op::WriteBlockData {
                    addr: 0x19,
                    cmd: 0x32,
                    data: packet[32..].to_vec()
                },
            ]
        );
        // The second block is LED 1's green and blue plus the CRC.
        assert_eq!(&packet[32..34], &[0x10, 0x20]);
        assert_eq!(sim.frames().len(), 2);
    }

    #[test]
    fn a_stick_without_its_light_bar_gets_nothing() {
        let (mock, _sim, mut dev) = one_stick(TITANIUM);
        dev.set_option("fitted", &json!(false)).unwrap();
        assert_eq!(dev.total_leds(), 0);
        assert!(dev.capabilities().notes.iter().any(|n| n.contains("No light bar")));
        mock.take_log();
        dev.write_frame(&[]).unwrap();
        assert!(mock.take_log().is_empty(), "no frame at all");
        assert!(dev.write_frame(&[Rgb::WHITE]).is_err());
        let drawing = dev.drawing().unwrap();
        assert_eq!(drawing.product.variant.as_deref(), Some("finned top, no light bar"));
        dev.set_option("fitted", &json!(true)).unwrap();
        assert_eq!(dev.total_leds(), 11);
    }

    #[test]
    fn led_count_option_switches_to_12_led_frames() {
        let (mock, _sim, mut dev) = one_stick(TITANIUM);
        let opts = dev.options();
        assert_eq!(opts[0].key, "led_count");
        assert_eq!(opts[0].default, json!(11.0));
        assert!(opts[0].help.contains("Corsair specifies 11"));
        assert_eq!(opts[0].group, None, "an expert setting");
        let keys: Vec<&str> = opts.iter().map(|o| o.key.as_str()).collect();
        assert_eq!(keys, ["led_count", "fitted", "reverse", "lit_by"]);
        assert_eq!(opts[2].default, json!(true));
        assert!(opts[1..3].iter().all(|o| o.group.as_deref() == Some("layout")));
        assert_eq!((opts[3].group.as_deref(), opts[3].default.clone()), (Some("use"), json!("Candela")));
        assert_eq!(dev.zones()[0].name, "Light bar");
        assert_eq!(dev.drawing().unwrap().leds.len(), 11);
        assert_eq!(dev.info().product.as_deref(), Some("corsair.dominator_titanium"));

        dev.set_option("led_count", &json!(12)).unwrap();
        assert_eq!(dev.total_leds(), 12);
        assert_eq!(dev.options()[0].value, json!(12.0));
        dev.set_option("reverse", &json!(false)).unwrap();
        let colors = vec![Rgb::new(1, 2, 3); 12];
        dev.write_frame(&colors).unwrap();
        let mut packet = vec![0x0C];
        packet.extend([1, 2, 3].repeat(12));
        packet.push(reference_crc(&packet));
        assert_eq!(
            mock.take_log(),
            vec![
                Op::WriteBlockData {
                    addr: 0x19,
                    cmd: 0x31,
                    data: packet[..32].to_vec()
                },
                Op::WriteBlockData {
                    addr: 0x19,
                    cmd: 0x32,
                    data: packet[32..38].to_vec()
                },
            ]
        );
        // Frames sized for the old count are refused without touching the bus.
        assert!(dev.write_frame(&colors[..11]).is_err());
        assert!(mock.log().is_empty());

        // Out-of-range values are clamped, bad types refused.
        dev.set_option("led_count", &json!(40)).unwrap();
        assert_eq!(dev.total_leds(), 12);
        dev.set_option("led_count", &json!(0)).unwrap();
        assert_eq!(dev.total_leds(), 1);
        assert!(dev.set_option("led_count", &json!("eleven")).is_err());
        assert!(dev.set_option("reverse", &json!(1)).is_err());
        assert!(dev.set_option("brightness", &json!(1)).is_err());
    }

    #[test]
    fn short_frames_fit_one_block() {
        let (mock, _sim, mut dev) = one_stick(0x0700);
        assert_eq!(dev.total_leds(), 10);
        assert!(
            !dev.capabilities()
                .notes
                .iter()
                .any(|n| n.contains("11 or 12"))
        );
        dev.write_frame(&[Rgb::WHITE; 10]).unwrap();
        let log = mock.log();
        assert_eq!(log.len(), 1);
        let Op::WriteBlockData {
            cmd: 0x31, data, ..
        } = &log[0]
        else {
            panic!("{log:?}")
        };
        assert_eq!(data.len(), 32);
        assert_eq!(data[0], 10);
        assert_eq!(data[31], reference_crc(&data[..31]));
    }

    #[test]
    fn a_failed_first_block_skips_the_second() {
        let (mock, _sim, mut dev) = one_stick(TITANIUM);
        mock.set_hook(|op| match op {
            Op::WriteBlockData { cmd: 0x31, .. } => Some(Err(DeviceError::Io("nack".into()))),
            _ => None,
        });
        assert!(dev.write_frame(&[Rgb::BLACK; 11]).is_err());
        assert_eq!(mock.log().len(), 1);
    }

    #[test]
    fn stop_writes_nothing() {
        let (mock, _sim, mut dev) = one_stick(TITANIUM);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::WHITE; 11]).unwrap();
        mock.take_log();
        dev.stop().unwrap();
        assert!(mock.log().is_empty());
    }

    #[test]
    fn info_block_decoding() {
        let mut raw = [0u8; 32];
        raw[0..4].copy_from_slice(&[0x1C, 0x1B, 0x11, 0x08]);
        raw[8] = 2;
        raw[9] = 1;
        raw[10..12].copy_from_slice(&300u16.to_le_bytes());
        raw[28] = 5;
        assert_eq!(
            parse_info(&raw),
            ControllerInfo {
                vid: 0x1B1C,
                pid: 0x0811,
                firmware: "1.2.300".into(),
                protocol: 5
            }
        );
    }

    #[test]
    fn frame_rate_is_conservative() {
        let fps = max_fps(11);
        assert!((5.0..=10.0).contains(&fps), "{fps}");
        assert!(max_fps(12) <= max_fps(10));
        let (_mock, _sim, dev) = one_stick(TITANIUM);
        let caps = dev.capabilities();
        assert_eq!(caps.output.max_fps(), Some(fps));
        assert!(caps.notes.iter().any(|n| n.contains("11 or 12")));
        assert!(caps.notes.iter().any(|n| n.contains("SMBus mutex")));
    }

    #[test]
    fn another_program_between_transactions_no_longer_spoils_the_information_block() {
        let sim = SimCorsairDram::new(TITANIUM, 4);
        let (mock, bus) = chipset(&[(0x19, sim.clone())]);
        // Another program reads a byte of the block whenever it has the bus.
        let other = sim.clone();
        mock.set_between(move || other.other_program_reads());

        // One transaction at a time, as detection used to read it: the other
        // program's reads come between, so bytes go missing and the CRC fails.
        let one_by_one = || -> DeviceResult<[u8; INFO_LEN]> {
            bus.write_byte_data(0x19, REG_SELECT_INFO, 0)?;
            bus.write_byte_data(0x19, REG_START_TRANSFER, 0)?;
            let mut raw = [0u8; INFO_LEN];
            for b in &mut raw {
                *b = bus.read_byte_data(0x19, REG_READ_NEXT)?;
            }
            let crc = bus.read_byte_data(0x19, REG_CHECKSUM)?;
            if crc == crc8(&raw) { Ok(raw) } else { Err(DeviceError::Protocol("checksum".into())) }
        };
        assert!(one_by_one().is_err());

        // As one sequence nothing comes between: it reads right, every time.
        mock.take_log();
        let raw = read_info(&bus, 0x19).unwrap();
        assert_eq!(parse_info(&raw).pid, TITANIUM);
        assert_eq!(mock.holds().len(), 1);
        let mut notes = Vec::new();
        let found = detect_paced(&bus, "piix4-0", &mut notes, Pace::NONE, None);
        assert_eq!(found.sticks.len(), 1, "{notes:?}");
        assert!(notes.is_empty(), "{notes:?}");

        // A frame's two blocks go in one hold too.
        let mut dev = found.sticks.into_iter().next().unwrap();
        mock.take_log();
        dev.write_frame(&[Rgb::WHITE; 11]).unwrap();
        let holds = mock.holds();
        assert_eq!(holds.len(), 1);
        assert_eq!(holds[0].iter().map(Op::addr).collect::<Vec<_>>(), [0x19, 0x19]);
    }

    #[test]
    fn a_stick_that_fails_twice_and_then_answers_is_found() {
        // The memory table lists four sticks; the one at 0x1F doesn't answer its
        // first two probes (no acknowledgement, as when another program has the bus).
        let (mock, bus, _sims) = four_sticks();
        let tries = silent_at_first(&mock, 0x1F, 2, || DeviceError::Io("no acknowledgement".into()));
        let table = corsair_table(&["DIMM_A1", "DIMM_A2", "DIMM_B1", "DIMM_B2"]);
        let expected = expected_sticks(&table);
        assert_eq!(expected.count(), 4);
        let mut notes = Vec::new();
        let found = detect_paced(&bus, "piix4-0", &mut notes, Pace::NONE, Some(&expected));
        assert_eq!(found.sticks.iter().map(|s| s.addr).collect::<Vec<_>>(), [0x19, 0x1B, 0x1D, 0x1F]);
        assert!(found.missing.is_none());
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(tries.load(Ordering::SeqCst), 3);

        // Without a memory table a silent address isn't tried again, but one where
        // the SMBus mutex wasn't had in time is.
        let (mock, bus, _sims) = four_sticks();
        silent_at_first(&mock, 0x1F, 2, || DeviceError::Timeout);
        let found = detect_paced(&bus, "piix4-0", &mut Vec::new(), Pace::NONE, None);
        assert_eq!(found.sticks.len(), 4);
        let (mock, bus, _sims) = four_sticks();
        silent_at_first(&mock, 0x1F, 1, || DeviceError::Io("no acknowledgement".into()));
        let found = detect_paced(&bus, "piix4-0", &mut Vec::new(), Pace::NONE, None);
        assert_eq!(found.sticks.len(), 3, "nothing says a stick is missing");
        assert!(found.missing.is_none());
        // Empty addresses aren't tried again either while every stick answered.
        let (mock, bus, _sims) = four_sticks();
        detect_paced(&bus, "piix4-0", &mut Vec::new(), Pace::NONE, Some(&expected));
        assert_eq!(mock.log().iter().filter(|op| op.addr() == 0x18).count(), 1);
    }

    #[test]
    fn a_spoiled_signature_read_is_tried_again_while_sticks_are_missing() {
        // The stick at 0x1D reads 0xFF at 0x43 the first time (a transfer another
        // program spoiled): with the memory table listing four, it's tried again.
        let spoiled = |mock: &MockBus| {
            let tries = Arc::new(AtomicUsize::new(0));
            let seen = Arc::clone(&tries);
            mock.set_hook(move |op| {
                if *op == (Op::ReadByteData { addr: 0x1D, cmd: 0x43 }) && seen.fetch_add(1, Ordering::SeqCst) < 1 {
                    return Some(Ok(Reply::Byte(0xFF)));
                }
                None
            });
            tries
        };
        let table = corsair_table(&["DIMM_A1", "DIMM_A2", "DIMM_B1", "DIMM_B2"]);
        let (mock, bus, _sims) = four_sticks();
        let tries = spoiled(&mock);
        let mut notes = Vec::new();
        let found = detect_paced(&bus, "piix4-0", &mut notes, Pace::NONE, Some(&expected_sticks(&table)));
        assert_eq!(found.sticks.iter().map(|s| s.addr).collect::<Vec<_>>(), [0x19, 0x1B, 0x1D, 0x1F]);
        assert!(found.missing.is_none() && notes.is_empty(), "{notes:?}");
        assert_eq!(tries.load(Ordering::SeqCst), 2);

        // Without a memory table nothing says a stick is missing: not tried again.
        let (mock, bus, _sims) = four_sticks();
        let tries = spoiled(&mock);
        let found = detect_paced(&bus, "piix4-0", &mut Vec::new(), Pace::NONE, None);
        assert_eq!(found.sticks.len(), 3);
        assert_eq!(tries.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_missing_fourth_stick_gets_a_note_and_is_looked_for_again_later() {
        let (mock, bus, sims) = four_sticks();
        let tries = silent_at_first(&mock, 0x1F, usize::MAX, || DeviceError::Io("no acknowledgement".into()));
        let table = corsair_table(&["DIMM_A1", "DIMM_A2", "DIMM_B1", "DIMM_B2"]);
        let mut notes = Vec::new();
        let found = detect_paced(&bus, "piix4-0", &mut notes, Pace::NONE, Some(&expected_sticks(&table)));
        assert_eq!(found.sticks.len(), 3);
        assert_eq!(tries.load(Ordering::SeqCst), 4, "the first try and three more rounds");
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(
            notes[0].contains("lists 4 Corsair DDR5 sticks (DIMM_A1, DIMM_A2, DIMM_B1, DIMM_B2), but 3 answered (at 0x19, 0x1B, 0x1D)"),
            "{}",
            notes[0]
        );
        assert!(notes[0].contains("Another program may be using the memory bus"), "{}", notes[0]);
        let missing = found.missing.expect("looked for again later");
        assert_eq!((missing.found.clone(), missing.want), (vec![0x19, 0x1B, 0x1D], 4));

        // The sticks found run; the look later touches only the other addresses.
        let mut kit = CorsairMemory::new(found.sticks, "piix4-0");
        assert_eq!(missing.look_paced(Pace::NONE), Vec::<u8>::new(), "still silent");
        mock.take_log();
        mock.clear_hook();
        assert_eq!(missing.look_paced(Pace::NONE), [0x1F]);
        let log = mock.take_log();
        assert!(log.iter().all(|op| ![0x19, 0x1B, 0x1D].contains(&op.addr())), "{log:?}");
        assert!(!log.iter().any(|op| matches!(op, Op::WriteBlockData { .. })));
        kit.write_frame(&[Rgb::WHITE; 33]).unwrap();
        assert!(sims[3].frames().is_empty(), "found later, opened with the next detection");
    }

    /// A stick that answers but can't be driven (an unknown product, a protocol
    /// without direct mode) is there, not missing: nothing is looked for again, so
    /// the memory bus isn't searched every while for good. With another stick
    /// silent too, the later look leaves the one that answered alone.
    #[test]
    fn a_stick_that_answers_but_cannot_be_driven_is_not_looked_for_again() {
        let table = corsair_table(&["DIMM_A1", "DIMM_A2", "DIMM_B1", "DIMM_B2"]);
        let expected = expected_sticks(&table);
        for odd in [SimCorsairDram::new(0x7FFF, 4), SimCorsairDram::new(TITANIUM, 3)] {
            let sims = [SimCorsairDram::new(TITANIUM, 4), SimCorsairDram::new(TITANIUM, 4), SimCorsairDram::new(TITANIUM, 4), odd];
            let at: Vec<(u8, SimCorsairDram)> = [0x19, 0x1B, 0x1D, 0x1F].into_iter().zip(sims).collect();
            let (_mock, bus) = chipset(&at);
            let mut notes = Vec::new();
            let found = detect_paced(&bus, "piix4-0", &mut notes, Pace::NONE, Some(&expected));
            assert_eq!(found.sticks.len(), 3);
            assert_eq!(notes.len(), 1, "only why the fourth isn't driven: {notes:?}");
            assert!(found.missing.is_none(), "all four answered");
        }

        let sims = [SimCorsairDram::new(TITANIUM, 4), SimCorsairDram::new(TITANIUM, 3)];
        let at: Vec<(u8, SimCorsairDram)> = [0x19, 0x1B].into_iter().zip(sims).collect();
        let (mock, bus) = chipset(&at);
        let found = detect_paced(&bus, "piix4-0", &mut Vec::new(), Pace::NONE, Some(&expected));
        let missing = found.missing.expect("two didn't answer");
        assert_eq!((missing.found.clone(), missing.want), (vec![0x19, 0x1B], 4));
        mock.take_log();
        assert_eq!(missing.look_paced(Pace::NONE), Vec::<u8>::new(), "the stick that can't be driven isn't news");
        assert!(mock.take_log().iter().all(|op| ![0x19, 0x1B].contains(&op.addr())));
    }

    #[test]
    fn the_memory_table_counts_corsair_ddr5_sticks_by_id_or_name() {
        let table = crate::mock::smbios_table_with_parts(&[
            ("DIMM_A2", 0x22, "Corsair", [0, 0], "CMT32GX5M2X6200C36"),
            ("DIMM_B2", 0x22, "Unknown", [0x02, 0x9E], "CMT32GX5M2X6200C36"),
            ("DIMM_A1", 0x22, "G Skill Intl", [0x04, 0xCD], "F5-6000J3038F16G"),
            ("DIMM_B1", 0x1A, "Corsair", [0x02, 0x9E], "CMW32GX4M2E3200C16"),
            // No maker named: Corsair's part number says it.
            ("DIMM_C1", 0x22, "Unknown", [0, 0], " cmt16gx5m2b5600c36 "),
            ("DIMM_C2", 0x22, "Unknown", [0, 0], "KF560C36BBEA-16"),
            ("DIMM_D1", 0x22, "Unknown", [0, 0], "CM"),
        ]);
        assert_eq!(expected_sticks(&table).slots, ["DIMM_A2", "DIMM_B2", "DIMM_C1"]);
        assert_eq!(expected_sticks(&[]).count(), 0);
    }

    #[test]
    fn a_stick_left_to_another_program_gets_nothing_and_keeps_its_place() {
        let (a, b) = (SimCorsairDram::new(TITANIUM, 4), SimCorsairDram::new(TITANIUM, 4));
        let (mock, bus) = chipset(&[(0x19, a.clone()), (0x1B, b.clone())]);
        let found = detect_with_gap(&bus, "piix4-0", &mut Vec::new(), Duration::ZERO);
        let mut mem = CorsairMemory::new(found, "piix4-0");
        let lit_by = mem.options().into_iter().find(|o| o.key == "s1b_lit_by").unwrap();
        assert_eq!((lit_by.label.as_str(), lit_by.group.as_deref()), ("Stick 2 (0x1B): Lit by", Some("use")));
        mem.set_option("s1b_lit_by", &json!("Another program")).unwrap();
        let zones: Vec<(String, usize)> = mem.zones().iter().map(|z| (z.name.clone(), z.led_count)).collect();
        assert_eq!(zones, [("Stick 1 (0x19)".to_string(), 11), ("Stick 2 (0x1B)".to_string(), 0)]);
        assert!(mem.capabilities().notes.iter().any(|n| n == "Stick 2 (0x1B): Left to another program: Candela sends this stick nothing."));
        assert_eq!(mem.setup().unwrap().limits["sticks"][1]["left"], json!(true));
        mock.take_log();
        mem.write_frame(&[Rgb::WHITE; 11]).unwrap();
        assert!(mock.log().iter().all(|op| op.addr() == 0x19), "the stick left alone gets nothing");
        assert!(b.frames().is_empty());
        // Its other options still apply, and it comes back as it was.
        mem.set_option("s1b_fitted", &json!(false)).unwrap();
        mem.set_option("s1b_fitted", &json!(true)).unwrap();
        assert_eq!(mem.zones()[1].led_count, 0, "still left");
        assert!(mem.set_option("s1b_lit_by", &json!("iCUE")).is_err());
        mem.set_option("s1b_lit_by", &json!("Candela")).unwrap();
        assert_eq!(mem.total_leds(), 22);
    }

    #[test]
    fn the_sticks_on_a_bus_are_one_memory_device() {
        let (a, b) = (SimCorsairDram::new(TITANIUM, 4), SimCorsairDram::new(TITANIUM, 4));
        // Found out of order: the device sorts them by address.
        let (mock, bus) = chipset(&[(0x1B, b.clone()), (0x19, a.clone())]);
        let mut notes = Vec::new();
        let mut found = detect_with_gap(&bus, "piix4-0", &mut notes, Duration::ZERO);
        found.reverse();
        let mut mem = CorsairMemory::new(found, "piix4-0");
        assert_eq!(mem.info().id, "corsair_dram:piix4-0");
        assert_eq!(mem.info().kind, DeviceKind::Memory);
        assert_eq!(mem.info().name, "Corsair Dominator Titanium RGB DDR5");
        let zones: Vec<(String, usize)> = mem.zones().iter().map(|z| (z.name.clone(), z.led_count)).collect();
        assert_eq!(zones, [("Stick 1 (0x19)".to_string(), 11), ("Stick 2 (0x1B)".to_string(), 11)]);
        assert_eq!(mem.drawing().unwrap().leds.len(), 22);

        // One frame for both: the first 11 colours to the first stick.
        mock.take_log();
        let colors: Vec<Rgb> = (0..22u8).map(|i| Rgb::new(i, 0, 0)).collect();
        mem.write_frame(&colors).unwrap();
        let writes: Vec<u8> = mock
            .log()
            .iter()
            .filter_map(|op| match op {
                Op::WriteBlockData { addr, cmd: 0x31, .. } => Some(*addr),
                _ => None,
            })
            .collect();
        assert_eq!(writes, [0x19, 0x1B]);
        // Reversed light bars: stick 1's first byte after the count is its LED 11 (colour 10).
        assert_eq!(a.frames()[0].1[1], 10);
        assert_eq!(b.frames()[0].1[1], 21);

        // Each stick's options, under its name.
        let keys: Vec<String> = mem.options().iter().map(|o| o.key.clone()).collect();
        assert!(keys.contains(&"s19_fitted".to_string()) && keys.contains(&"s1b_reverse".to_string()), "{keys:?}");
        assert!(mem.options().iter().any(|o| o.label.starts_with("Stick 2 (0x1B): ")));
        mem.set_option("s1b_fitted", &json!(false)).unwrap();
        assert_eq!(mem.total_leds(), 11);
        assert_eq!(mem.zones()[1].led_count, 0);
        assert!(mem.set_option("s1c_fitted", &json!(false)).is_err(), "no such stick");
        assert!(mem.set_option("fitted", &json!(false)).is_err());
        assert!(mem.write_frame(&colors).is_err(), "now 11 LEDs");
        mock.take_log();
        mem.write_frame(&colors[..11]).unwrap();
        assert!(mock.log().iter().all(|op| !matches!(op, Op::WriteBlockData { addr: 0x1B, .. })), "the finned stick gets nothing");
    }

    #[test]
    fn frames_follow_the_slots_the_user_puts_the_sticks_in() {
        let (a, b) = (SimCorsairDram::new(TITANIUM, 4), SimCorsairDram::new(TITANIUM, 4));
        let (_mock, bus) = chipset(&[(0x19, a.clone()), (0x1B, b.clone())]);
        let found = detect_with_gap(&bus, "piix4-0", &mut Vec::new(), Duration::ZERO);
        let mut mem = CorsairMemory::new(found, "piix4-0");
        let setup = mem.setup().unwrap();
        assert_eq!(setup.value, json!({"slots": 4, "rotation": 0, "sticks": {"s19": 2, "s1b": 4}}));
        // The stick at 0x1B is in the first slot: it is zone 1 and gets the first colours.
        mem.set_setup(&json!({"slots": 4, "sticks": {"s19": 2, "s1b": 1}})).unwrap();
        assert_eq!(mem.zones()[0].name, "Stick 2 (0x1B)");
        let colors: Vec<Rgb> = (0..22u8).map(|i| Rgb::new(i, 0, 0)).collect();
        mem.write_frame(&colors).unwrap();
        // Reversed bars: each stick's first byte after the count is its last colour.
        assert_eq!(b.frames()[0].1[1], 10);
        assert_eq!(a.frames()[0].1[1], 21);
        assert!(mem.set_setup(&json!({"sticks": {"s19": 1, "s1b": 1}})).is_err());
        assert_eq!(mem.zones()[0].name, "Stick 2 (0x1B)", "a refused setup changes nothing");
        mem.set_setup(&json!({"slots": 8, "rotation": 90})).unwrap();
        assert_eq!(mem.drawing().unwrap().size_mm[0], 135.9, "lying");
    }

    /// The sticks are written one after another: each after the first gets the
    /// lighting as it stands when its turn comes, so they don't trail each other.
    #[test]
    fn each_stick_after_the_first_gets_the_newest_lighting() {
        let (a, b) = (SimCorsairDram::new(TITANIUM, 4), SimCorsairDram::new(TITANIUM, 4));
        let (_mock, bus) = chipset(&[(0x19, a.clone()), (0x1B, b.clone())]);
        let found = detect_with_gap(&bus, "piix4-0", &mut Vec::new(), Duration::ZERO);
        let mut mem = CorsairMemory::new(found, "piix4-0");
        let mut asked = 0;
        let mut fresher = || {
            asked += 1;
            Some(vec![Rgb::new(9, 9, 9); 22])
        };
        mem.write_frame_fresh(&[Rgb::new(1, 1, 1); 22], &mut fresher).unwrap();
        assert_eq!(asked, 1, "once, before the second stick");
        assert_eq!(a.frames()[0].1[1], 1, "the first stick shows the frame it was given");
        assert_eq!(b.frames()[0].1[1], 9, "the second the lighting as it stood by then");
        // Nothing newer, or a frame of another length: the frame given.
        mem.write_frame_fresh(&[Rgb::new(2, 2, 2); 22], &mut || None).unwrap();
        mem.write_frame_fresh(&[Rgb::new(3, 3, 3); 22], &mut || Some(vec![Rgb::new(7, 7, 7); 5])).unwrap();
        // A frame is two blocks: the first block of the second and third frames.
        assert_eq!((b.frames()[2].1[1], b.frames()[4].1[1]), (2, 3));
    }

    #[test]
    fn sticks_on_two_segments_are_one_device() {
        let sims: Vec<SimCorsairDram> = (0..10).map(|_| SimCorsairDram::new(TITANIUM, 4)).collect();
        let first: Vec<(u8, SimCorsairDram)> = (0..8).map(|i| (0x18 + i as u8, sims[i].clone())).collect();
        let (_m1, bus1) = chipset(&first);
        let (_m2, bus2) = chipset(&[(0x18, sims[8].clone()), (0x19, sims[9].clone())]);
        let one = detect_with_gap(&bus1, "piix4-0", &mut Vec::new(), Duration::ZERO);
        let two = detect_with_gap(&bus2, "piix4-2", &mut Vec::new(), Duration::ZERO);
        assert_eq!((one.len(), two.len()), (8, 2));
        let mut mem = CorsairMemory::from_segments(vec![("piix4-0".into(), one), ("piix4-2".into(), two)]);
        assert_eq!(mem.info().id, "corsair_dram:piix4-0");
        assert_eq!(mem.zones().len(), 10);
        assert_eq!(mem.zones()[9].name, "Stick 10 (bus 2, 0x19)");
        let setup = mem.setup().unwrap();
        assert_eq!(setup.value["slots"], 12);
        assert_eq!(setup.value["sticks"]["b1s19"], 10);
        assert!(mem.options().iter().any(|o| o.key == "b1s18_reverse"));
        mem.set_option("b1s18_fitted", &json!(false)).unwrap();
        assert_eq!(mem.zones()[8].led_count, 0);
        mem.write_frame(&vec![Rgb::new(1, 2, 3); 9 * 11]).unwrap();
        assert!(sims[8].frames().is_empty() && !sims[9].frames().is_empty());
    }
}

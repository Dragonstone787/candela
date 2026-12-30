//! Tests of the memory-stick lighting driver, on mock buses only: the golden
//! packets of section 13 byte for byte, a refusal for every row of section 11 and
//! for the parts this version doesn't build (G1, G2, G4), the search's rules
//! (makers, the move, resume, an abandoned mutex, once per boot), the sticks'
//! frames and hand-back, and the makers' sources. Kingston FURY and HyperX (G8,
//! G9, G10, G17-G19) have their own part near the end.

use super::detect::{self, FoundStick};
use super::gate::{Chip, Memory, Port, Rules, Scope, Session};
use super::kingston::{self, Clock};
use super::makers::{self, Board, Maker, MemoryDevice, Stick, TableKind};
use super::protocol::{self as p, Generation};
use super::sticks::Running;
use super::*;
use crate::bus::{Op, Reply, SharedBus};
use crate::mock::{MockBus, SimDevice, SimEne};
use candela_core::{Device, DeviceError, DeviceResult, Rgb, ZoneLayout};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

mod corsair;

// ---------------------------------------------------------------------------
// Helpers

/// A request in section 13's notation, with the bytes as they go on the wire
/// (a word's low byte first).
fn wire(op: &Op) -> String {
    match op {
        Op::ReadByte { addr } => format!("RB {addr:02X}"),
        Op::ReadByteData { addr, cmd } => format!("R {addr:02X}: {cmd:02X}"),
        Op::WriteByteData { addr, cmd, value } => format!("W {addr:02X}: {cmd:02X} {value:02X}"),
        Op::ReadWordData { addr, cmd } => format!("RW {addr:02X}: {cmd:02X}"),
        Op::WriteWordData { addr, cmd, value } => {
            let [lo, hi] = value.to_le_bytes();
            format!("W {addr:02X}: {cmd:02X} {lo:02X} {hi:02X}")
        }
        Op::WriteBlockData { addr, cmd, data } => {
            let bytes: Vec<String> = data.iter().map(|b| format!("{b:02X}")).collect();
            format!(
                "BW {addr:02X}: {cmd:02X} {:02X} {}",
                data.len(),
                bytes.join(" ")
            )
        }
        other => format!("{other:?}"),
    }
}

/// Asserts that `golden` appears in `log` in this order (other requests may come
/// between its lines).
fn assert_in_order(log: &[String], golden: &[String]) {
    let mut at = 0;
    for line in golden {
        match log[at..].iter().position(|l| l == line) {
            Some(i) => at += i + 1,
            None => panic!(
                "{line:?} missing (in order) from the log:\n{}",
                log.join("\n")
            ),
        }
    }
}

fn lines(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// What the memory table says of a plain desktop stick (5.5): 64 bits wide
/// without check bits, a DIMM, type detail "synchronous" and "unbuffered".
const PLAIN_DIMM: TableKind = TableKind {
    total_width: 64,
    data_width: 64,
    form_factor: 0x09,
    type_detail: 0x4080,
};

/// A stick as the firmware's memory table lists it, with one part number per
/// maker (so sticks of one maker make one kit, section 14, question 33).
fn table_stick(memory: Memory, maker: Maker) -> Stick {
    Stick {
        memory: Some(memory),
        by_id: Some(maker),
        part: format!("{maker:?}-KIT"),
        kind: Some(PLAIN_DIMM),
        ..Stick::default()
    }
}

/// A board whose memory table lists one stick of each of `makers` (by maker id).
fn board(memory: Memory, makers: &[Maker]) -> Board {
    Board {
        table: makers.iter().map(|m| table_stick(memory, *m)).collect(),
        files: Vec::new(),
        unread: Vec::new(),
    }
}

fn settings(f: impl FnOnce(&mut DramSettings)) -> DramSettings {
    let mut s = DramSettings::default();
    f(&mut s);
    s
}

fn alone() -> Running {
    Arc::new(Vec::<String>::new)
}

/// A mock memory bus, opened as the platform code opens it, and a run of the
/// driver with no waits.
struct Rig {
    mock: MockBus,
    bus: SharedBus,
    run: Run,
}

impl Rig {
    fn new() -> Self {
        let mock = MockBus::new("test memory SMBus");
        let bus = SharedBus::spawn_memory(Box::new(mock.clone()), &addresses()).unwrap();
        Self {
            mock,
            bus,
            run: Run {
                gap: Duration::ZERO,
                look_every: Duration::ZERO,
                kit: kingston::Kit::new(Duration::ZERO, Duration::ZERO),
                ..Run::default()
            },
        }
    }

    fn detect(&mut self, settings: &DramSettings, board: &Board) -> Detected {
        self.detect_at(settings, board, alone(), Instant::now())
    }

    fn detect_at(
        &mut self,
        settings: &DramSettings,
        board: &Board,
        running: Running,
        now: Instant,
    ) -> Detected {
        self.run
            .detect(&self.bus, "piix4-0", settings, board, running, now)
    }

    fn log(&self) -> Vec<String> {
        self.mock.log().iter().map(wire).collect()
    }

    fn take_log(&self) -> Vec<String> {
        self.mock.take_log().iter().map(wire).collect()
    }
}

/// A DDR5 hub (5.3): MR0, MR1 and MR11 answer; nothing else does.
fn hub(mr11: u8) -> impl SimDevice {
    move |op: &Op| match op {
        Op::ReadByteData { cmd: 0x00, .. } => Ok(Reply::Byte(0x51)),
        Op::ReadByteData { cmd: 0x01, .. } => Ok(Reply::Byte(0x18)),
        Op::ReadByteData { cmd: 0x0B, .. } => Ok(Reply::Byte(mr11)),
        other => Err(DeviceError::Io(format!("the hub doesn't answer {other:?}"))),
    }
}

/// A DDR4 SPD: byte 2 reads 0x0C (5.1).
fn ddr4_spd() -> impl SimDevice {
    |op: &Op| match op {
        Op::ReadByteData { cmd: 0x02, .. } => Ok(Reply::Byte(0x0C)),
        other => Err(DeviceError::Io(format!("the SPD doesn't answer {other:?}"))),
    }
}

/// Kingston FURY's chip (4.2): every register reads as a word whose high byte is
/// its value (the low byte is junk, 0x5A); words 1 to 4 spell "FURY", word 6
/// holds the model. It starts in its rainbow (effect 0x01) at brightness 80, as in
/// G17. A byte write sets a register.
#[derive(Clone)]
struct SimKingston(Arc<Mutex<KingstonChip>>);

struct KingstonChip {
    regs: [u8; 256],
    /// Reads that fail before the next is answered.
    fail_reads: u32,
    /// Writes to the register that fail before the next goes through.
    fail_writes: Option<(u8, u32)>,
}

impl SimKingston {
    fn new(model: u8) -> Self {
        let mut regs = [0u8; 256];
        regs[1..5].copy_from_slice(b"FURY");
        regs[6] = model;
        regs[0x09] = 0x01;
        regs[0x20] = 80;
        Self(Arc::new(Mutex::new(KingstonChip {
            regs,
            fail_reads: 0,
            fail_writes: None,
        })))
    }

    fn reg(&self, reg: u8) -> u8 {
        self.0.lock().unwrap().regs[usize::from(reg)]
    }

    fn set(&self, reg: u8, value: u8) {
        self.0.lock().unwrap().regs[usize::from(reg)] = value;
    }

    fn fail_reads(&self, n: u32) {
        self.0.lock().unwrap().fail_reads = n;
    }

    fn fail_writes(&self, reg: u8, n: u32) {
        self.0.lock().unwrap().fail_writes = Some((reg, n));
    }
}

impl SimDevice for SimKingston {
    fn handle(&mut self, op: &Op) -> DeviceResult<Reply> {
        let mut chip = self.0.lock().unwrap();
        match op {
            Op::ReadWordData { cmd, .. } => {
                if chip.fail_reads > 0 {
                    chip.fail_reads -= 1;
                    return Err(DeviceError::Io("no answer".into()));
                }
                Ok(Reply::Word((u16::from(chip.regs[usize::from(*cmd)]) << 8) | 0x5A))
            }
            Op::WriteByteData { cmd, value, .. } => {
                if let Some((reg, n)) = chip.fail_writes.as_mut()
                    && *reg == *cmd
                    && *n > 0
                {
                    *n -= 1;
                    return Err(DeviceError::Io("no acknowledge".into()));
                }
                chip.regs[usize::from(*cmd)] = *value;
                Ok(Reply::Done)
            }
            other => Err(DeviceError::Io(format!("Kingston chip doesn't answer {other:?}"))),
        }
    }
}

fn kingston(model: u8) -> SimKingston {
    SimKingston::new(model)
}

/// HyperX's one chip at 0x27 (2.5.2): something answers the receive byte, each
/// of 0xA0-0xAF answers what `answers` holds (its own number on the real chip),
/// and a byte write sets a register.
#[derive(Clone)]
struct SimHyperx(Arc<Mutex<([u8; 16], [u8; 256])>>);

impl SimHyperx {
    fn new() -> Self {
        Self::answering(std::array::from_fn(|n| 0xA0 + n as u8))
    }

    fn answering(answers: [u8; 16]) -> Self {
        Self(Arc::new(Mutex::new((answers, [0; 256]))))
    }

    fn reg(&self, reg: u8) -> u8 {
        self.0.lock().unwrap().1[usize::from(reg)]
    }
}

impl SimDevice for SimHyperx {
    fn handle(&mut self, op: &Op) -> DeviceResult<Reply> {
        let mut chip = self.0.lock().unwrap();
        match op {
            Op::ReadByte { .. } => Ok(Reply::Byte(0)),
            Op::ReadByteData { cmd: cmd @ 0xA0..=0xAF, .. } => Ok(Reply::Byte(chip.0[usize::from(cmd - 0xA0)])),
            Op::WriteByteData { cmd, value, .. } => {
                chip.1[usize::from(*cmd)] = *value;
                Ok(Reply::Done)
            }
            other => Err(DeviceError::Io(format!("HyperX chip doesn't answer {other:?}"))),
        }
    }
}

fn hyperx() -> SimHyperx {
    SimHyperx::new()
}

/// An ENE memory chip with `version` and `leds` LEDs.
fn ene(version: &str, leds: u8) -> SimEne {
    SimEne::new(version, &[0, 0, leds])
}

/// A T-Force Xtreem chip (2.6): its signature, the pointer, byte and block
/// writes, reads at the pointer.
#[derive(Clone)]
struct SimXtreem(Arc<Mutex<(Vec<u8>, u16)>>);

impl SimXtreem {
    fn new() -> Self {
        Self(Arc::new(Mutex::new((vec![0; 0x1_0000], 0))))
    }

    fn reg(&self, reg: u16) -> u8 {
        self.0.lock().unwrap().0[usize::from(reg)]
    }
}

impl SimDevice for SimXtreem {
    fn handle(&mut self, op: &Op) -> DeviceResult<Reply> {
        let mut s = self.0.lock().unwrap();
        match op {
            Op::ReadByte { .. } => Ok(Reply::Byte(0)),
            Op::ReadByteData {
                cmd: cmd @ 0x90..=0xA0,
                ..
            } => Ok(Reply::Byte(cmd - 0x80)),
            Op::ReadByteData { cmd: 0x00, .. } => Ok(Reply::Byte(0)),
            Op::ReadByteData { cmd: 0x81, .. } => Ok(Reply::Byte(s.0[usize::from(s.1)])),
            Op::WriteWordData {
                cmd: 0x00, value, ..
            } => {
                s.1 = value.swap_bytes();
                Ok(Reply::Done)
            }
            Op::WriteByteData {
                cmd: 0x01, value, ..
            } => {
                let at = usize::from(s.1);
                s.0[at] = *value;
                s.1 = s.1.wrapping_add(1);
                Ok(Reply::Done)
            }
            Op::WriteBlockData {
                cmd: 0x03, data, ..
            } => {
                for &b in data {
                    let at = usize::from(s.1);
                    s.0[at] = b;
                    s.1 = s.1.wrapping_add(1);
                }
                Ok(Reply::Done)
            }
            other => Err(DeviceError::Io(format!(
                "Xtreem chip doesn't answer {other:?}"
            ))),
        }
    }
}

/// ENE DDR4 sticks that all wake up at 0x77 and move as 2.3.3 describes: a stick
/// takes the address written to 0x80F9 when the slot written to 0x80F8 just
/// before is its own. Reads where several sticks share an address answer from
/// the first (identical sticks read alike).
#[derive(Clone, Default)]
struct Dimms(Arc<Mutex<Vec<(u8, u8, SimEne)>>>);

impl Dimms {
    fn add(&self, slot: u8, version: &str, leds: u8) -> SimEne {
        let chip = ene(version, leds);
        self.0
            .lock()
            .unwrap()
            .push((slot, p::POWER_ON, chip.clone()));
        chip
    }

    fn addresses(&self) -> Vec<u8> {
        self.0.lock().unwrap().iter().map(|(_, a, _)| *a).collect()
    }

    /// A stick another program already moved to `addr`.
    fn add_at(&self, slot: u8, addr: u8, version: &str, leds: u8) -> SimEne {
        let chip = ene(version, leds);
        self.0.lock().unwrap().push((slot, addr, chip.clone()));
        chip
    }

    /// Answers at every address of the ENE list but `skip`.
    fn attach_except(&self, mock: &MockBus, skip: &[u8]) {
        for addr in p::ENE_LIST.into_iter().filter(|a| !skip.contains(a)) {
            let dimms = self.clone();
            mock.attach(addr, move |op: &Op| dimms.handle(addr, op));
        }
    }

    fn attach(&self, mock: &MockBus) {
        self.attach_except(mock, &[]);
    }

    fn handle(&self, at: u8, op: &Op) -> DeviceResult<Reply> {
        let mut dimms = self.0.lock().unwrap();
        let mut reply = None;
        for (slot, addr, chip) in dimms.iter_mut().filter(|d| d.1 == at) {
            let r = chip.clone().handle(op);
            if let Op::WriteByteData {
                cmd: 0x01, value, ..
            } = op
            {
                let st = chip.state();
                if st.pointer == p::MOVE_ADDRESS + 1 && st.regs[usize::from(p::MOVE_SLOT)] == *slot
                {
                    *addr = value >> 1;
                }
            }
            reply.get_or_insert(r);
        }
        reply.unwrap_or_else(|| Err(DeviceError::Io(format!("nothing acknowledged 0x{at:02X}"))))
    }
}

fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

// ---------------------------------------------------------------------------
// Golden packets (section 13)

#[test]
fn g3_the_ddr5_hub_is_read_for_mr0_mr1_and_mr11() {
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    let on = settings(|s| s.ene_ddr5 = true);
    let found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::GSkill]));
    assert!(found.devices.is_empty());
    assert_in_order(&rig.log(), &lines(&["R 51: 00", "R 51: 01", "R 51: 0B"]));
    // Only reads went to the hub addresses.
    assert!(
        rig.mock
            .log()
            .iter()
            .all(|op| !p::SPD.contains(&op.addr()) || !op.is_write())
    );
}

/// G5: the ENE identity at `addr`, in the order of 6.3.
fn g5(addr: u8) -> Vec<String> {
    let mut g = vec![format!("RB {addr:02X}")];
    g.extend((0xA0..=0xAF).map(|c| format!("R {addr:02X}: {c:02X}")));
    for i in 0..16 {
        g.push(format!("W {addr:02X}: 00 10 {:02X}", 0x30 + i));
        g.push(format!("R {addr:02X}: 81"));
    }
    for i in 0..16 {
        g.push(format!("W {addr:02X}: 00 10 {i:02X}"));
        g.push(format!("R {addr:02X}: 81"));
    }
    g.push(format!("W {addr:02X}: 00 1C 02"));
    g.push(format!("R {addr:02X}: 81"));
    g
}

#[test]
fn g5_and_g7_an_ene_ddr4_stick_is_identified_driven_and_handed_back() {
    let mut rig = Rig::new();
    let chip = ene("DIMM_LED-0102", 5);
    rig.mock.attach(0x71, chip.clone());
    let on = settings(|s| s.ene_ddr4 = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::GSkill]));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    let log = rig.take_log();
    assert_in_order(&log, &g5(0x71));
    // The search never wrote anything.
    assert!(
        rig.mock
            .log()
            .iter()
            .all(|op| !op.is_write() || matches!(op, Op::WriteWordData { cmd: 0, .. }))
    );

    let dev = &mut found.devices[0];
    assert_eq!(dev.info().name, "G.Skill Trident Z RGB (0x71)");
    assert_eq!(dev.info().id, "dram_lighting:piix4-0:71");
    assert_eq!(dev.zones().len(), 1);
    assert_eq!(dev.zones()[0].led_count, 5);
    assert_eq!(dev.zones()[0].layout, ZoneLayout::Linear);
    dev.start().unwrap();
    dev.write_frame(&[
        rgb(255, 0, 0),
        rgb(0, 0, 255),
        rgb(0, 255, 0),
        rgb(255, 255, 255),
        rgb(0, 0, 0),
    ])
    .unwrap();
    dev.stop().unwrap();
    let g7 = lines(&[
        "W 71: 00 80 20",
        "W 71: 01 01",
        "W 71: 00 80 A0",
        "W 71: 01 01",
        "W 71: 00 80 00",
        "BW 71: 03 03 FF 00 00",
        "W 71: 00 80 03",
        "BW 71: 03 03 00 FF 00",
        "W 71: 00 80 06",
        "BW 71: 03 03 00 00 FF",
        "W 71: 00 80 09",
        "BW 71: 03 03 FF FF FF",
        "W 71: 00 80 0C",
        "BW 71: 03 03 00 00 00",
        "W 71: 00 80 20",
        "W 71: 01 00",
        "W 71: 00 80 A0",
        "W 71: 01 01",
    ]);
    assert_in_order(&rig.log(), &g7);
    // No apply after a frame (6.4), and never 0xAA.
    assert!(!rig.log().contains(&"W 71: 01 AA".to_string()));
    assert_eq!(chip.reg(p::DIRECT_MODE), 0, "handed back");
    assert_eq!(
        &chip.state().regs[0x8000..0x800F],
        &[
            0xFF, 0, 0, 0, 0xFF, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0
        ]
    );
}

#[test]
fn g7_second_generation_colours_start_at_0x8100() {
    let mut rig = Rig::new();
    rig.mock.attach(0x72, ene("AUDA0-E6K5-0101", 10));
    let on = settings(|s| s.ene_ddr4 = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::Geil]));
    let dev = &mut found.devices[0];
    assert_eq!(dev.info().name, "GeIL Super Luce RGB (0x72)");
    assert_eq!(dev.zones()[0].led_count, 10);
    dev.start().unwrap();
    rig.mock.take_log();
    dev.write_frame(&[rgb(1, 2, 3); 10]).unwrap();
    let log = rig.log();
    assert_eq!(log.len(), 20, "one pointer and one block write per LED");
    assert_eq!(log[0], "W 72: 00 81 00");
    assert_eq!(log[1], "BW 72: 03 03 01 03 02");
    assert_eq!(log[2], "W 72: 00 81 03");
    assert_eq!(log[18], "W 72: 00 81 1B");
}

#[test]
fn g5b_and_g7b_an_ene_ddr5_stick_takes_colours_through_its_static_effect() {
    let mut rig = Rig::new();
    rig.mock.attach(0x53, hub(0x00));
    let chip = ene("AUDA0-E6K5-0101", 8);
    {
        // The stick's own state (2.3.1: rainbow at power-on).
        let mut st = chip.state();
        st.regs[0x8021] = 5;
        st.regs[0x8022] = 2;
        st.regs[0x8023] = 1;
        for i in 0..24 {
            st.regs[0x8160 + i] = 0x40 + i as u8;
        }
    }
    rig.mock.attach(0x73, chip.clone());
    let on = settings(|s| s.ene_ddr5 = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::GSkill]));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    let mut g5b = lines(&["R 53: 00"]);
    for i in 0..16 {
        g5b.push(format!("W 73: 00 10 {i:02X}"));
        g5b.push("R 73: 81".into());
    }
    g5b.extend(lines(&["W 73: 00 1C 02", "R 73: 81"]));
    assert_in_order(&rig.take_log(), &g5b);

    let dev = &mut found.devices[0];
    assert_eq!(
        dev.info().name,
        "G.Skill Trident Z5 RGB / Z5 Neo RGB (0x73)"
    );
    assert_eq!(dev.zones()[0].led_count, 8);
    dev.start().unwrap();
    let mut frame = vec![rgb(0, 0, 0); 8];
    frame[0] = rgb(255, 0, 0);
    dev.write_frame(&frame).unwrap();
    let mut g7b = lines(&[
        "W 73: 00 80 20",
        "W 73: 01 00",
        "W 73: 00 80 21",
        "W 73: 01 01",
    ]);
    for i in 0..24u8 {
        g7b.push(format!("W 73: 00 81 {:02X}", 0x60 + i));
        g7b.push(format!("W 73: 01 {:02X}", if i == 0 { 0xFF } else { 0 }));
    }
    g7b.extend(lines(&["W 73: 00 80 A0", "W 73: 01 01"]));
    assert_in_order(&rig.take_log(), &g7b);
    assert_eq!(chip.reg(0x8021), 1, "static");

    // Only the byte that changed goes out, then the apply (8).
    frame[0] = rgb(255, 0, 7);
    dev.write_frame(&frame).unwrap();
    assert_eq!(
        rig.take_log(),
        lines(&[
            "W 73: 00 81 61",
            "W 73: 01 07",
            "W 73: 00 80 A0",
            "W 73: 01 01"
        ])
    );
    // Nothing changed: nothing goes out. After forget_shown, every byte again.
    dev.write_frame(&frame).unwrap();
    assert!(rig.take_log().is_empty());
    dev.forget_shown();
    dev.write_frame(&frame).unwrap();
    assert_eq!(rig.take_log().len(), 2 * 24 + 2);

    // Hand-back (6.4): effect, speed, direction and the colours read at start,
    // each byte with its own pointer write, then the apply.
    dev.stop().unwrap();
    let mut back = lines(&[
        "W 73: 00 80 21",
        "W 73: 01 05",
        "W 73: 00 80 22",
        "W 73: 01 02",
        "W 73: 00 80 23",
        "W 73: 01 01",
    ]);
    for i in 0..24u8 {
        back.push(format!("W 73: 00 81 {:02X}", 0x60 + i));
        back.push(format!("W 73: 01 {:02X}", 0x40 + i));
    }
    back.extend(lines(&["W 73: 00 80 A0", "W 73: 01 01"]));
    assert_eq!(rig.take_log(), back);
    assert_eq!(chip.reg(0x8021), 5);
    assert_eq!(chip.reg(0x8022), 2);
    assert_eq!(chip.reg(0x8023), 1);
    assert_eq!(chip.reg(0x8177), 0x40 + 23);
}

#[test]
fn g6_the_move_probes_from_the_last_address_taken_and_moves_slot_1_to_0x71() {
    let mut rig = Rig::new();
    let dimms = Dimms::default();
    dimms.add(1, "DIMM_LED-0102", 5);
    dimms.attach(&rig.mock);
    let on = settings(|s| {
        s.ene_ddr4 = true;
        s.ene_ddr4_move = true;
    });
    let found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::GSkill]));
    assert_eq!(dimms.addresses(), [0x71]);
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert_eq!(found.devices[0].info().id, "dram_lighting:piix4-0:71");

    // Round 0 took 0x70 (no stick in slot 0); round 1 is G6.
    let log = rig.log();
    let round_0_end = log
        .iter()
        .position(|l| l == "W 77: 01 E0")
        .expect("round 0 wrote 0x70");
    let round_1: Vec<String> = log[round_0_end + 1..]
        .iter()
        .filter(|l| l.starts_with("RB") || l.starts_with("W 77"))
        .cloned()
        .collect();
    assert_eq!(
        round_1[..8],
        lines(&[
            "RB 77",
            "RB 70",
            "RB 71",
            "W 77: 00 80 F8",
            "W 77: 01 01",
            "W 77: 00 80 F9",
            "W 77: 01 E2",
            "RB 77",
        ])
    );
    // Before each round, 0x77's presence and signature were read again.
    let before_round_1 = &log[round_0_end + 1..];
    assert_in_order(
        before_round_1,
        &lines(&["RB 77", "R 77: A0", "R 77: AF", "RB 70"]),
    );
    // The four writes of a round go out in one hold.
    let holds = rig.mock.holds();
    assert!(holds.iter().any(|h| h.iter().map(wire).collect::<Vec<_>>()
        == lines(&[
            "W 77: 00 80 F8",
            "W 77: 01 01",
            "W 77: 00 80 F9",
            "W 77: 01 E2"
        ])));
}

#[test]
fn every_stick_waiting_at_0x77_gets_its_own_address() {
    let mut rig = Rig::new();
    let dimms = Dimms::default();
    for slot in [0, 2, 3] {
        dimms.add(slot, "DIMM_LED-0103", 5);
    }
    dimms.attach(&rig.mock);
    let on = settings(|s| {
        s.ene_ddr4 = true;
        s.ene_ddr4_move = true;
    });
    let found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::TeamGroup; 3]));
    assert_eq!(dimms.addresses(), [0x70, 0x72, 0x73]);
    let names: Vec<&str> = found
        .devices
        .iter()
        .map(|d| d.info().name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "T-Force Delta RGB (0x70)",
            "T-Force Delta RGB (0x72)",
            "T-Force Delta RGB (0x73)"
        ]
    );
}

/// G8, and section 14, question 42: the five identity words, read alone. Before
/// wave 2 this asserted a recognised note and no device; now a stick that passes
/// is lit, still without a write during the search.
#[test]
fn g8_kingston_is_identified_from_its_identity_and_model_words_without_the_begin_write() {
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    rig.mock.attach(0x61, kingston(0x11));
    let on = settings(|s| s.kingston = true);
    let found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::Kingston]));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert_eq!(found.devices[0].info().name, "Kingston FURY Renegade RGB DDR5 (0x61)");
    assert_eq!(found.devices[0].info().vendor, "Kingston");
    let at_61: Vec<String> = rig.log().into_iter().filter(|l| l.contains("61")).collect();
    assert_eq!(
        at_61,
        lines(&[
            "RW 61: 01",
            "RW 61: 02",
            "RW 61: 03",
            "RW 61: 04",
            "RW 61: 06",
        ]),
    );
    assert!(
        rig.mock.log().iter().all(|op| !op.is_write()),
        "no write at all"
    );
}

#[test]
fn g11_the_xtreem_strip_is_folded() {
    let mut rig = Rig::new();
    let chip = SimXtreem::new();
    rig.mock.attach(0x70, chip.clone());
    let on = settings(|s| s.xtreem = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::TeamGroup]));
    let dev = &mut found.devices[0];
    assert_eq!(dev.info().name, "T-Force Xtreem ARGB (0x70)");
    assert_eq!(dev.zones()[0].led_count, 15);
    dev.start().unwrap();
    let mut frame = vec![rgb(0, 0, 0); 15];
    frame[1] = rgb(0, 255, 0);
    dev.write_frame(&frame).unwrap();
    assert_in_order(
        &rig.log(),
        &lines(&[
            "W 70: 00 E0 20",
            "W 70: 01 01",
            "W 70: 00 E0 2F",
            "W 70: 01 01",
        ]),
    );
    assert_in_order(
        &rig.log(),
        &lines(&["W 70: 00 E1 2A", "BW 70: 03 03 00 00 FF"]),
    );
    assert_eq!(
        [chip.reg(0xE12A), chip.reg(0xE12B), chip.reg(0xE12C)],
        [0, 0, 0xFF]
    );
    dev.stop().unwrap();
    assert_in_order(
        &rig.log(),
        &lines(&[
            "W 70: 00 E0 20",
            "W 70: 01 00",
            "W 70: 00 E0 2F",
            "W 70: 01 01",
        ]),
    );
    assert_eq!(chip.reg(p::XTREEM_DIRECT), 0);
}

#[test]
fn the_xtreem_fold_puts_every_logical_led_in_its_own_slot() {
    let slots: Vec<usize> = (0..15).map(p::xtreem_slot).collect();
    assert_eq!(slots, [0, 14, 1, 13, 2, 12, 3, 11, 4, 10, 5, 9, 6, 8, 7]);
    let mut sorted = slots.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (0..15).collect::<Vec<_>>());
}

// ---------------------------------------------------------------------------
// The gate: parts this version doesn't build (G1, G2, G4, G9, G10) and every row
// of section 11.

/// A session with every family on and the given board, sticks found at 0x70
/// (ENE DDR4, DDR4 boards) or 0x73 (ENE DDR5), an Xtreem at 0x39, Kingston
/// allowed at every slot, and 0x77 ready to move.
fn everything_on(memory: Memory) -> Arc<Session> {
    let rules = Rules {
        board: Some(memory),
        slot_search: true,
        ene_ddr4: true,
        ene_move: true,
        power_on: true,
        xtreem: true,
        kingston: true,
        hyperx: true,
        corsair: true,
        left_out: false,
    };
    let s = Session::new(rules, Arc::new(AtomicU64::new(0)), 0);
    match memory {
        Memory::Ddr4 => {
            // The gate counts an identity only after it saw the signature.
            s.sign(0x70);
            s.sign_xtreem(0x39);
            s.verify(
                0x70,
                Chip::EneDdr4 {
                    generation: Generation::First,
                    leds: 5,
                },
            );
            s.verify(0x39, Chip::Xtreem);
            s.sign(p::POWER_ON);
            s.ready_to_move();
        }
        Memory::Ddr5 => {
            for hid in 0..8 {
                s.allow_ene_ddr5(hid);
            }
            s.sign(0x73);
            s.verify(0x73, Chip::EneDdr5 { leds: 8 });
        }
    }
    for n in 0..8 {
        s.allow_kingston(n);
    }
    s
}

fn refused(session: &Session, scope: Scope, ops: &[Op]) -> bool {
    session.check(scope, ops).is_err()
}

fn write_byte(addr: u8, cmd: u8, value: u8) -> Op {
    Op::WriteByteData { addr, cmd, value }
}

/// Every kind of write to `addr`.
fn every_write(addr: u8) -> Vec<Op> {
    vec![
        write_byte(addr, 0x0B, 0x04),
        Op::WriteWordData {
            addr,
            cmd: 0x00,
            value: 0,
        },
        Op::WriteBlockData {
            addr,
            cmd: 0x03,
            data: vec![1, 2, 3],
        },
        Op::I2cWrite {
            addr,
            data: vec![0],
        },
    ]
}

/// Every kind of request to `addr`.
fn every_request(addr: u8) -> Vec<Op> {
    let mut ops = every_write(addr);
    ops.extend([
        Op::ReadByte { addr },
        Op::ReadByteData { addr, cmd: 0x00 },
        Op::ReadByteData { addr, cmd: 0xA0 },
        Op::ReadByteData { addr, cmd: 0x02 },
        Op::ReadWordData { addr, cmd: 0x01 },
        Op::ReadBlockData { addr, cmd: 0x00 },
        Op::I2cRead { addr, len: 1 },
        Op::ReadI2cBlock {
            addr,
            cmd: 0,
            len: 1,
        },
    ]);
    ops
}

fn assert_all_refused(session: &Session, ops: &[Op], why: &str) {
    for op in ops {
        assert!(
            refused(session, Scope::Detect, std::slice::from_ref(op)),
            "{why}: {op:?} went through"
        );
    }
}

#[test]
fn g1_and_g2_ddr4_page_commands_and_maker_reads_are_not_in_this_version() {
    let s = everything_on(Memory::Ddr4);
    // G1: the page query and the page-0 command.
    assert_all_refused(
        &s,
        &[
            Op::ReadByte { addr: 0x36 },
            Op::I2cWrite {
                addr: 0x36,
                data: vec![0],
            },
        ],
        "G1",
    );
    // G2: the type read is the slot search's; the page-1 command and the maker
    // id reads aren't.
    assert!(!refused(
        &s,
        Scope::Detect,
        &[Op::ReadByteData {
            addr: 0x51,
            cmd: 0x02
        }]
    ));
    assert_all_refused(
        &s,
        &[
            Op::I2cWrite {
                addr: 0x37,
                data: vec![0],
            },
            Op::ReadByteData {
                addr: 0x51,
                cmd: 0x40,
            },
            Op::ReadByteData {
                addr: 0x51,
                cmd: 0x41,
            },
            Op::ReadByteData {
                addr: 0x51,
                cmd: 0x49,
            },
        ],
        "G2",
    );
}

#[test]
fn g4_the_ddr5_hub_page_is_never_switched() {
    let s = everything_on(Memory::Ddr5);
    assert!(
        !refused(
            &s,
            Scope::Detect,
            &[Op::ReadByteData {
                addr: 0x51,
                cmd: 0x0B
            }]
        ),
        "G3's read"
    );
    assert_all_refused(
        &s,
        &[
            write_byte(0x51, 0x0B, 0x04),
            Op::ReadByteData {
                addr: 0x51,
                cmd: 0x80,
            },
            Op::ReadByteData {
                addr: 0x51,
                cmd: 0x81,
            },
            write_byte(0x51, 0x0B, 0x00),
        ],
        "G4",
    );
}

/// G9 and G10 before the identity passed: every write is refused, from the
/// search and from the stick's own port. (Before wave 2 they were refused
/// always; the frames that go through now are G17's and G18's, further down.)
#[test]
fn g9_and_g10_kingston_and_hyperx_frames_are_refused_before_the_identity() {
    let s = everything_on(Memory::Ddr5);
    let g9 = [
        write_byte(0x61, 0x08, 0x53),
        write_byte(0x63, 0x08, 0x53),
        write_byte(0x61, 0x09, 0x10),
        write_byte(0x61, 0x50, 0xFF),
        write_byte(0x61, 0x52, 0x00),
        write_byte(0x61, 0x51, 0x00),
        write_byte(0x61, 0x08, 0x44),
    ];
    assert_all_refused(&s, &g9, "G9");
    for op in &g9 {
        assert!(refused(&s, Scope::Stick(op.addr()), std::slice::from_ref(op)), "G9 from the stick: {op:?}");
    }
    let s = everything_on(Memory::Ddr4);
    let g10 = [
        write_byte(0x27, 0xE1, 0x01),
        write_byte(0x27, 0xE5, 0x21),
        write_byte(0x27, 0x11, 0x00),
        write_byte(0x27, 0x13, 0xFF),
        write_byte(0x27, 0x21, 0x64),
        write_byte(0x27, 0xE1, 0x02),
        write_byte(0x27, 0xE1, 0x03),
    ];
    assert_all_refused(&s, &g10, "G10");
    for op in &g10 {
        assert!(refused(&s, Scope::Stick(p::HYPERX), std::slice::from_ref(op)), "G10 from the chip: {op:?}");
    }
}

#[test]
fn section_11_writes_to_spds_and_hubs() {
    for memory in [Memory::Ddr4, Memory::Ddr5] {
        let s = everything_on(memory);
        for addr in p::SPD {
            assert_all_refused(&s, &every_write(addr), "any write to an SPD or hub");
            for (cmd, value) in [
                (0x0B, 0x08),
                (0x0B, 0x0C),
                (0x0C, 0x01),
                (0x0D, 0x01),
                (0x1A, 0x01),
                (0x80, 0x00),
            ] {
                assert!(
                    refused(&s, Scope::Detect, &[write_byte(addr, cmd, value)]),
                    "hub register {cmd:02X}"
                );
            }
        }
    }
}

#[test]
fn section_11_ddr4_protection_and_page_commands() {
    let s = everything_on(Memory::Ddr4);
    for addr in [0x30, 0x31, 0x33, 0x34, 0x35, 0x36, 0x37] {
        assert_all_refused(&s, &every_request(addr), "protection and page commands");
    }
}

#[test]
fn section_11_pmics_thermal_sensors_and_rcds() {
    let s = everything_on(Memory::Ddr5);
    for addr in (0x40..=0x4F)
        .chain(0x10..=0x17)
        .chain(0x30..=0x37)
        .chain(0x58..=0x5F)
    {
        assert_all_refused(&s, &every_request(addr), "PMIC, thermal sensor or RCD");
    }
    // 0x60-0x67: only Kingston's identity words, never a write.
    for addr in 0x60..=0x67 {
        assert_all_refused(&s, &every_write(addr), "PMIC 2 / Kingston DDR5");
        assert!(!refused(
            &s,
            Scope::Detect,
            &[Op::ReadWordData { addr, cmd: 0x01 }]
        ));
        assert!(refused(
            &s,
            Scope::Detect,
            &[Op::ReadWordData { addr, cmd: 0x09 }]
        ));
        assert!(refused(
            &s,
            Scope::Detect,
            &[Op::ReadByteData { addr, cmd: 0x00 }]
        ));
    }
    let s = everything_on(Memory::Ddr4);
    for addr in 0x18..=0x1F {
        assert_all_refused(&s, &every_write(addr), "DDR4 thermal sensor");
    }
    // Without a filled slot, not even Kingston's reads.
    let bare = Session::new(
        Rules {
            board: Some(Memory::Ddr5),
            ..Rules::default()
        },
        Arc::default(),
        0,
    );
    assert!(refused(
        &bare,
        Scope::Detect,
        &[Op::ReadWordData {
            addr: 0x61,
            cmd: 0x01
        }]
    ));
}

#[test]
fn section_11_the_ene_save_is_never_sent() {
    for (memory, addr) in [(Memory::Ddr4, 0x70), (Memory::Ddr5, 0x73)] {
        let s = everything_on(memory);
        let save = p::write_register(addr, p::APPLY_REG, p::SAVE);
        assert!(refused(&s, Scope::Detect, &save));
        assert!(refused(&s, Scope::Stick(addr), &save));
        assert!(!refused(
            &s,
            Scope::Stick(addr),
            &p::write_register(addr, p::APPLY_REG, p::APPLY)
        ));
    }
}

fn move_hold(slot: u8, target: u8) -> Vec<Op> {
    [
        p::write_register(p::POWER_ON, p::MOVE_SLOT, slot),
        p::write_register(p::POWER_ON, p::MOVE_ADDRESS, target << 1),
    ]
    .concat()
}

#[test]
fn section_11_the_move_needs_an_identified_0x77_on_a_ddr4_board() {
    let s = everything_on(Memory::Ddr4);
    assert!(
        !refused(&s, Scope::Detect, &move_hold(0, 0x71)),
        "every condition holds"
    );
    // Each round needs the presence and signature reads again.
    assert!(refused(&s, Scope::Detect, &move_hold(1, 0x72)));
    s.sign(p::POWER_ON);
    assert!(!refused(&s, Scope::Detect, &move_hold(1, 0x72)));
    // So one hold carries one round at most.
    s.sign(p::POWER_ON);
    assert!(refused(
        &s,
        Scope::Detect,
        &[move_hold(2, 0x73), move_hold(3, 0x74)].concat()
    ));
    assert!(
        !refused(&s, Scope::Detect, &move_hold(2, 0x73)),
        "the refused hold spent nothing"
    );

    // An unidentified 0x77.
    let rules = Rules {
        board: Some(Memory::Ddr4),
        ene_ddr4: true,
        ene_move: true,
        ..Rules::default()
    };
    let fresh = Session::new(rules.clone(), Arc::default(), 0);
    assert!(refused(&fresh, Scope::Detect, &move_hold(0, 0x71)));
    fresh.sign(p::POWER_ON);
    assert!(
        refused(&fresh, Scope::Detect, &move_hold(0, 0x71)),
        "signature alone isn't enough"
    );
    // Identified, but the move isn't allowed.
    let no_move = Session::new(
        Rules {
            ene_move: false,
            ..rules
        },
        Arc::default(),
        0,
    );
    no_move.sign(p::POWER_ON);
    no_move.ready_to_move();
    assert!(refused(&no_move, Scope::Detect, &move_hold(0, 0x71)));
    // From a stick's port.
    let s = everything_on(Memory::Ddr4);
    assert!(refused(&s, Scope::Stick(p::POWER_ON), &move_hold(0, 0x71)));
}

#[test]
fn section_11_never_a_move_on_a_ddr5_board() {
    let s = everything_on(Memory::Ddr5);
    s.sign(p::POWER_ON);
    s.ready_to_move();
    for addr in 0x70..=0x77 {
        let hold: Vec<Op> = move_hold(0, 0x71)
            .into_iter()
            .map(|op| match op {
                Op::WriteWordData { cmd, value, .. } => Op::WriteWordData { addr, cmd, value },
                Op::WriteByteData { cmd, value, .. } => Op::WriteByteData { addr, cmd, value },
                other => other,
            })
            .collect();
        assert!(refused(&s, Scope::Detect, &hold), "0x{addr:02X}");
    }
}

#[test]
fn at_0x77_the_pointer_goes_out_only_on_the_way_to_the_move() {
    let version = p::read_register(p::POWER_ON, p::VERSION);
    let rules = Rules {
        board: Some(Memory::Ddr4),
        ene_ddr4: true,
        power_on: true,
        ..Rules::default()
    };
    // The signature passed, but the move isn't allowed: reads only.
    let no_move = Session::new(rules.clone(), Arc::default(), 0);
    no_move.sign(p::POWER_ON);
    assert!(!refused(
        &no_move,
        Scope::Detect,
        &[Op::ReadByteData {
            addr: p::POWER_ON,
            cmd: 0xA0
        }]
    ));
    assert!(refused(&no_move, Scope::Detect, &version));
    // Elsewhere in the list the identity test goes on as usual.
    no_move.sign(0x71);
    assert!(!refused(
        &no_move,
        Scope::Detect,
        &p::read_register(0x71, p::VERSION)
    ));
    // With the move allowed, the full identity test of 7.1.4 step 2.
    let with_move = Session::new(
        Rules {
            ene_move: true,
            ..rules
        },
        Arc::default(),
        0,
    );
    assert!(
        refused(&with_move, Scope::Detect, &version),
        "not before the signature"
    );
    with_move.sign(p::POWER_ON);
    assert!(!refused(&with_move, Scope::Detect, &version));
    // On a DDR5 board 0x77 is the stick of HID 7, at an address of its own: the
    // identity test as at any other DDR5 stick, after its signature (before the
    // third check the pointer went out there without one: section 14, question 31).
    let s = everything_on(Memory::Ddr5);
    assert!(refused(&s, Scope::Detect, &version));
    s.sign(p::POWER_ON);
    assert!(!refused(&s, Scope::Detect, &version));
}

/// Section 11 (third check): while another maker's stick may be on the board,
/// nothing at all goes to 0x77 on a DDR4 board, not even the receive byte, which
/// locked up the bus with Patriot sticks (OpenRGB issues 6104 and 6135).
#[test]
fn section_11_nothing_at_0x77_unless_every_slot_holds_an_ene_makers_stick() {
    let rules = Rules {
        board: Some(Memory::Ddr4),
        ene_ddr4: true,
        ene_move: true,
        ..Rules::default()
    };
    let s = Session::new(rules, Arc::default(), 0);
    s.sign(p::POWER_ON);
    s.ready_to_move();
    assert_all_refused(&s, &every_request(p::POWER_ON), "mixed board");
    assert!(refused(&s, Scope::Detect, &move_hold(0, 0x70)));
    // The rest of the list is read as before.
    assert!(!refused(&s, Scope::Detect, &[Op::ReadByte { addr: 0x71 }]));
    // The search never asks, and its handle doesn't even forward 0x77.
    let mut rig = Rig::new();
    let dimms = Dimms::default();
    dimms.add(0, "DIMM_LED-0102", 5);
    dimms.add_at(1, 0x71, "DIMM_LED-0102", 5);
    dimms.attach(&rig.mock);
    let on = settings(|s| {
        s.ene_ddr4 = true;
        s.ene_ddr4_move = true;
    });
    let found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::GSkill, Maker::Kingston]));
    assert!(rig.mock.log().iter().all(|op| op.addr() != p::POWER_ON), "{:?}", rig.log());
    assert_eq!(found.devices.len(), 1, "the stick another program moved is found");
    assert!(
        found.notes.iter().any(|n| n.contains("nothing was sent to 0x77")),
        "{:?}",
        found.notes
    );
    let f = detect::families(&on, &board(Memory::Ddr4, &[Maker::GSkill, Maker::Kingston]), Memory::Ddr4);
    assert!(f.ene_ddr4 && !f.power_on && !f.ene_move);
    assert!(!detect::addresses(Memory::Ddr4, &f, false).contains(&p::POWER_ON));
}

#[test]
fn after_an_abandoned_mutex_the_search_tests_only_known_sticks_and_moves_nothing() {
    let mock = MockBus::new("memory");
    let dimms = Dimms::default();
    dimms.add(0, "DIMM_LED-0102", 5);
    dimms.attach(&mock);
    mock.attach(0x70, ene("DIMM_LED-0102", 5));
    let bus = SharedBus::spawn_memory(Box::new(mock.clone()), &addresses()).unwrap();
    let s = everything_on(Memory::Ddr4);
    let port = Port::new(&bus, Arc::clone(&s), Scope::Detect, &addresses());
    // The hold that takes the abandoned mutex: a read, so it goes out.
    mock.abandon_mutex();
    port.send(vec![Op::ReadByte { addr: p::POWER_ON }]).unwrap();
    assert!(s.saw_abandoned());
    assert!(!s.verified(0x70), "every identity mark is spent");
    s.sign(p::POWER_ON);
    s.ready_to_move();
    assert!(refused(&s, Scope::Detect, &move_hold(0, 0x71)));
    assert!(
        refused(&s, Scope::Detect, &[Op::ReadByte { addr: 0x72 }]),
        "no new address"
    );
    assert!(
        !refused(&s, Scope::Detect, &[Op::ReadByte { addr: 0x70 }]),
        "the stick found before"
    );
    assert!(!refused(
        &s,
        Scope::Stick(0x70),
        &[Op::ReadByteData {
            addr: 0x70,
            cmd: 0xA0
        }]
    ));
    // A later hold with a write that takes an abandoned mutex sends nothing.
    s.verify(
        0x70,
        Chip::EneDdr4 {
            generation: Generation::First,
            leds: 5,
        },
    );
    mock.take_log();
    mock.abandon_mutex();
    assert!(
        port.send(p::write_register(0x70, p::DIRECT_MODE, 1))
            .is_err()
    );
    assert!(mock.log().is_empty());
    assert!(!s.verified(0x70), "spent again");
    assert_eq!(dimms.addresses(), [0x77]);
}

#[test]
fn section_11_never_a_move_to_0x4f_0x66_0x67_0x77_or_above() {
    for target in [0x4F, 0x66, 0x67, 0x77, 0x78, 0x7E, 0x50, 0x27] {
        let s = everything_on(Memory::Ddr4);
        assert!(
            refused(&s, Scope::Detect, &move_hold(0, target)),
            "0x{target:02X}"
        );
    }
    let s = everything_on(Memory::Ddr4);
    assert!(
        refused(&s, Scope::Detect, &move_hold(8, 0x71)),
        "slot numbers end at 7"
    );
    // An odd target byte, a half move, or a move with something else in its hold.
    let mut odd = move_hold(0, 0x71);
    odd[3] = write_byte(p::POWER_ON, 0x01, (0x71 << 1) | 1);
    assert!(refused(&s, Scope::Detect, &odd));
    assert!(refused(&s, Scope::Detect, &move_hold(0, 0x71)[..2]));
    let mut swapped = move_hold(0, 0x71);
    swapped.swap(0, 2);
    swapped.swap(1, 3);
    assert!(refused(&s, Scope::Detect, &swapped));
}

#[test]
fn section_11_the_xtreem_move_is_not_in_this_version() {
    let s = everything_on(Memory::Ddr4);
    for reg in [p::XTREEM_MOVE_SLOT, p::XTREEM_MOVE_ADDRESS] {
        assert!(refused(
            &s,
            Scope::Detect,
            &p::write_register(0x39, reg, 0x01)
        ));
        assert!(refused(
            &s,
            Scope::Stick(0x39),
            &p::write_register(0x39, reg, 0x01)
        ));
    }
    // The ENE move at an Xtreem's address neither.
    assert!(refused(
        &s,
        Scope::Detect,
        &p::write_register(0x39, p::MOVE_SLOT, 0)
    ));
}

/// Before wave 2 nothing at all was written there; now nothing is before the
/// identity passed, from any scope (the writes after it: the G17-G19 tests).
#[test]
fn section_11_kingston_and_hyperx_registers_are_never_written_before_the_identity() {
    let s = everything_on(Memory::Ddr4);
    let mut ops = Vec::new();
    for addr in (0x58..=0x5F).chain([0x27]) {
        for cmd in [
            0x08, 0x09, 0x0B, 0x0C, 0x1D, 0x20, 0x23, 0x27, 0x30, 0x4F, 0x50, 0xD1, 0xDD, 0xE1,
            0xE3, 0xE5, 0xEE,
        ] {
            for value in [0x00, 0x02, 0x03, 0x10, 0x44, 0x53] {
                ops.push(write_byte(addr, cmd, value));
            }
        }
        ops.extend(every_write(addr));
    }
    assert_all_refused(&s, &ops, "Kingston or HyperX write");
    for op in &ops {
        assert!(refused(&s, Scope::Stick(op.addr()), std::slice::from_ref(op)), "{op:?}");
    }
}

/// No request this driver can make is a quick write: [`Op`] has none (section
/// 11). A new kind of request must be added here, and to the gate, on purpose.
#[test]
fn section_11_there_is_no_quick_write_to_send() {
    let kinds = every_request(0x70);
    for op in &kinds {
        let quick = match op {
            Op::ReadByte { .. }
            | Op::ReadByteData { .. }
            | Op::WriteByteData { .. }
            | Op::ReadWordData { .. }
            | Op::WriteWordData { .. }
            | Op::ReadBlockData { .. }
            | Op::WriteBlockData { .. }
            | Op::I2cRead { .. }
            | Op::ReadI2cBlock { .. }
            | Op::I2cWrite { .. } => false,
        };
        assert!(!quick);
    }
    // And the gate refuses what this driver never sends, wherever.
    let s = everything_on(Memory::Ddr4);
    for op in [
        Op::ReadBlockData { addr: 0x70, cmd: 0 },
        Op::I2cRead { addr: 0x70, len: 1 },
        Op::ReadI2cBlock {
            addr: 0x70,
            cmd: 0,
            len: 1,
        },
        Op::I2cWrite {
            addr: 0x70,
            data: vec![],
        },
    ] {
        assert!(refused(&s, Scope::Detect, &[op]));
    }
}

#[test]
fn section_11_no_blind_scans_and_nothing_at_0x78_and_above() {
    let s = everything_on(Memory::Ddr4);
    for addr in [0x08, 0x20, 0x40, 0x48, 0x4E, 0x4F, 0x66, 0x67, 0x69] {
        assert_all_refused(&s, &every_request(addr), "address no identified maker uses");
    }
    for addr in 0x78..=0x7F {
        assert_all_refused(&s, &every_request(addr), "0x78 and above");
        assert!(refused(&s, Scope::Stick(addr), &[Op::ReadByte { addr }]));
    }
    // A family that is off reads nothing at its addresses.
    let rules = Rules {
        board: Some(Memory::Ddr4),
        xtreem: true,
        ..Rules::default()
    };
    let xtreem_only = Session::new(rules, Arc::default(), 0);
    // (0xA0 belongs to both signatures; 0xA1 only to ENE's.)
    assert!(
        refused(
            &xtreem_only,
            Scope::Detect,
            &[Op::ReadByteData {
                addr: 0x70,
                cmd: 0xA1
            }]
        ),
        "ENE identity"
    );
    assert!(!refused(
        &xtreem_only,
        Scope::Detect,
        &[Op::ReadByteData {
            addr: 0x70,
            cmd: 0xA0
        }]
    ));
    assert!(refused(
        &xtreem_only,
        Scope::Detect,
        &[Op::ReadByte { addr: 0x77 }]
    ));
    assert!(!refused(
        &xtreem_only,
        Scope::Detect,
        &[Op::ReadByteData {
            addr: 0x70,
            cmd: 0x90
        }]
    ));
    assert!(
        refused(&xtreem_only, Scope::Detect, &[Op::ReadByte { addr: 0x27 }]),
        "HyperX is off"
    );
    // No memory type known: nothing at all.
    let unknown = Session::new(Rules::default(), Arc::default(), 0);
    for addr in [0x50, 0x70, 0x77, 0x39] {
        assert_all_refused(&unknown, &every_request(addr), "memory type unknown");
    }
}

#[test]
fn writes_go_only_to_sticks_identified_in_this_session_with_their_own_registers() {
    let s = everything_on(Memory::Ddr4);
    // 0x72 never passed its identity test.
    assert!(refused(
        &s,
        Scope::Detect,
        &p::write_register(0x72, p::DIRECT_MODE, 1)
    ));
    // 0x70 (first generation, 5 LEDs): its direct block only, the mode and apply
    // values of 6.4 only.
    let ok = [
        p::write_register(0x70, p::DIRECT_MODE, 1),
        p::write_register(0x70, p::DIRECT_MODE, 0),
        p::write_register(0x70, p::APPLY_REG, p::APPLY),
        p::write_register(0x70, 0x8000, 0xFF),
        p::write_register(0x70, 0x800E, 0xFF),
        vec![p::pointer(0x70, 0x800C), p::block_here(0x70, &[1, 2, 3])],
    ];
    for hold in &ok {
        assert!(!refused(&s, Scope::Stick(0x70), hold), "{hold:?}");
    }
    let not = [
        p::write_register(0x70, p::DIRECT_MODE, 2),
        p::write_register(0x70, p::APPLY_REG, 0x02),
        p::write_register(0x70, 0x800F, 0xFF),
        p::write_register(0x70, 0x8100, 0xFF),
        p::write_register(0x70, p::EFFECT, 1),
        p::write_register(0x70, 0x1000, 0),
        vec![p::pointer(0x70, 0x800F), p::block_here(0x70, &[1, 2, 3])],
        vec![p::pointer(0x70, 0x8001), p::block_here(0x70, &[1, 2, 3])],
        vec![p::pointer(0x70, 0x8000), p::block_here(0x70, &[1, 2, 3, 4])],
    ];
    for hold in &not {
        assert!(refused(&s, Scope::Stick(0x70), hold), "{hold:?}");
    }
    // A stick's port reaches only its own address.
    assert!(refused(
        &s,
        Scope::Stick(0x39),
        &p::write_register(0x70, p::DIRECT_MODE, 1)
    ));
    // DDR5: the effect colours, 0x8020 = 0, the effect bytes; not the direct block.
    let s = everything_on(Memory::Ddr5);
    assert!(!refused(
        &s,
        Scope::Stick(0x73),
        &p::write_register(0x73, 0x8177, 1)
    ));
    assert!(refused(
        &s,
        Scope::Stick(0x73),
        &p::write_register(0x73, 0x8178, 1)
    ));
    assert!(refused(
        &s,
        Scope::Stick(0x73),
        &p::write_register(0x73, p::DIRECT_MODE, 1)
    ));
    assert!(refused(
        &s,
        Scope::Stick(0x73),
        &p::write_register(0x73, 0x8100, 1)
    ));
    assert!(refused(
        &s,
        Scope::Stick(0x73),
        &[p::pointer(0x73, 0x8160), p::block_here(0x73, &[1, 2, 3])]
    ));
}

#[test]
fn a_pointer_write_goes_out_only_with_its_data() {
    let s = everything_on(Memory::Ddr4);
    assert!(
        refused(&s, Scope::Stick(0x70), &[p::pointer(0x70, p::DIRECT_MODE)]),
        "pointer alone"
    );
    assert!(
        refused(&s, Scope::Stick(0x70), &[p::write_here(0x70, 1)]),
        "data alone"
    );
    assert!(
        refused(&s, Scope::Stick(0x70), &[p::read_here(0x70)]),
        "read alone"
    );
    assert!(
        refused(
            &s,
            Scope::Detect,
            &[p::pointer(0x70, p::DIRECT_MODE), p::write_here(0x39, 1)]
        ),
        "data at another address"
    );
    assert!(!refused(
        &s,
        Scope::Stick(0x70),
        &p::read_register(0x70, p::DIRECT_MODE)
    ));
}

#[test]
fn a_refused_request_never_reaches_the_bus() {
    let mock = MockBus::new("every address");
    let everything: Vec<u8> = (0x03..=0x7F).collect();
    let bus = SharedBus::spawn(Box::new(mock.clone()), &everything).unwrap();
    let s = everything_on(Memory::Ddr4);
    let port = Port::new(&bus, Arc::clone(&s), Scope::Detect, &everything);
    for hold in [
        p::write_register(0x70, p::APPLY_REG, p::SAVE),
        vec![write_byte(0x50, 0x0B, 0x04)],
        vec![Op::ReadByte { addr: 0x7E }],
        vec![Op::ReadByte { addr: 0x70 }, write_byte(0x61, 0x08, 0x53)],
    ] {
        assert!(matches!(port.send(hold), Err(DeviceError::Protocol(_))));
    }
    assert!(mock.log().is_empty());
    // A stick's port: the gate, and a handle that forwards only its address.
    let port = Port::new(&bus, Arc::clone(&s), Scope::Stick(0x70), &[0x70]);
    assert!(port.send(p::read_register(0x39, p::VERSION)).is_err());
    assert!(mock.log().is_empty());
}

#[test]
fn only_the_port_reaches_the_bus() {
    let sources = [
        ("mod.rs", include_str!("mod.rs")),
        ("detect.rs", include_str!("detect.rs")),
        ("sticks.rs", include_str!("sticks.rs")),
        ("protocol.rs", include_str!("protocol.rs")),
        ("makers.rs", include_str!("makers.rs")),
        ("kingston.rs", include_str!("kingston.rs")),
    ];
    let calls = [
        ".execute(",
        ".execute_all(",
        ".execute_all_unless_abandoned(",
        ".hold_unless_abandoned(",
        ".read_byte(",
        ".read_byte_data(",
        ".write_byte_data(",
        ".read_word_data(",
        ".write_word_data(",
        ".read_block_data(",
        ".write_block_data(",
        ".i2c_read(",
        ".i2c_write(",
        ".read_i2c_block(",
    ];
    for (name, src) in sources {
        for call in calls {
            assert!(!src.contains(call), "{name} calls {call}");
        }
    }
    // Since the fix round the port's one way to the bus is the hold that tells a
    // missed SMBus lock apart (Port::hold, which Port::send calls).
    let gate = include_str!("gate.rs");
    for call in calls {
        let expected = usize::from(call == ".hold_unless_abandoned(");
        assert_eq!(gate.matches(call).count(), expected, "gate.rs and {call}");
    }
    let hold = gate.find("pub(crate) fn hold(").unwrap();
    let check = gate[hold..].find("self.session.check(").unwrap();
    let execute = gate[hold..].find(".hold_unless_abandoned(").unwrap();
    assert!(check < execute, "the check comes before the bus");
    let send = gate.find("pub(crate) fn send(").unwrap();
    assert!(gate[send..hold].contains("self.hold(ops)"), "send goes through hold");
}

#[test]
fn every_hold_is_one_address_and_every_pointer_comes_with_its_data() {
    let mut rig = Rig::new();
    rig.mock.attach(0x39, SimXtreem::new());
    let dimms = Dimms::default();
    dimms.add_at(5, 0x71, "DIMM_LED-0102", 5);
    dimms.add(2, "DIMM_LED-0102", 5);
    dimms.attach_except(&rig.mock, &[0x39]);
    let on = settings(|s| {
        s.ene_ddr4 = true;
        s.ene_ddr4_move = true;
        s.xtreem = true;
    });
    // One kit (the move asks for it, section 14, question 33): TeamGroup's, so the
    // Xtreem is looked for too.
    let mut found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::TeamGroup; 3]));
    assert_eq!(found.devices.len(), 3, "{:?}", found.notes);
    assert_eq!(dimms.addresses(), [0x71, 0x73]);
    for dev in &mut found.devices {
        dev.start().unwrap();
        let n = dev.zones()[0].led_count;
        dev.write_frame(&vec![rgb(9, 8, 7); n]).unwrap();
        dev.stop().unwrap();
    }
    for hold in rig.mock.holds() {
        let addr = hold[0].addr();
        assert!(hold.iter().all(|op| op.addr() == addr), "{hold:?}");
        for (i, op) in hold.iter().enumerate() {
            let pointer = p::pointed(op).is_some();
            let data = matches!(
                op,
                Op::ReadByteData { cmd: 0x81, .. }
                    | Op::WriteByteData { cmd: 0x01, .. }
                    | Op::WriteBlockData { cmd: 0x03, .. }
            );
            if pointer {
                assert!(
                    hold.get(i + 1)
                        .is_some_and(|n| p::pointed(n).is_none() && n.addr() == addr),
                    "{hold:?}"
                );
            }
            if data {
                assert!(i > 0 && p::pointed(&hold[i - 1]).is_some(), "{hold:?}");
            }
        }
        // Short holds (8): at most the four writes of a move.
        assert!(hold.len() <= 4, "{hold:?}");
    }
}

// ---------------------------------------------------------------------------
// Searching: makers, switches, the move's conditions, resume and an abandoned
// mutex, once per boot.

#[test]
fn nothing_is_probed_without_a_covered_maker_or_a_known_memory_type() {
    let all = settings(|s| {
        s.ene_ddr5 = true;
        s.ene_ddr4 = true;
        s.ene_ddr4_move = true;
        s.xtreem = true;
        s.kingston = true;
    });
    for b in [
        Board::default(),
        board(Memory::Ddr5, &[]),
        Board {
            table: vec![Stick::default()],
            files: Vec::new(),
            unread: Vec::new(),
        },
        Board {
            table: vec![
                table_stick(Memory::Ddr4, Maker::GSkill),
                table_stick(Memory::Ddr5, Maker::GSkill),
            ],
            files: Vec::new(),
            unread: Vec::new(),
        },
        Board {
            table: vec![Stick {
                memory: Some(Memory::Ddr5),
                ..Stick::default()
            }],
            files: Vec::new(),
            unread: Vec::new(),
        },
    ] {
        let mut rig = Rig::new();
        let found = rig.detect(&all, &b);
        assert!(rig.mock.log().is_empty(), "{b:?}");
        assert!(found.devices.is_empty());
        assert_eq!(found.notes.len(), 1, "{:?}", found.notes);
        assert!(found.notes[0].contains("nothing was probed"));
    }
}

#[test]
fn a_family_looks_only_for_its_makers_on_its_memory_type() {
    let all = settings(|s| {
        s.ene_ddr5 = true;
        s.ene_ddr4 = true;
        s.ene_ddr4_move = true;
        s.xtreem = true;
        s.kingston = true;
    });
    let f = detect::families(&all, &board(Memory::Ddr5, &[Maker::GSkill]), Memory::Ddr5);
    assert!(f.ene_ddr5 && !f.ene_ddr4 && !f.xtreem && !f.kingston && !f.hyperx);
    // KLEVV DDR5 sticks are never looked for (section 14, question 37): this
    // asserted ene_ddr5 for a KLEVV board before the third check.
    let f = detect::families(&all, &board(Memory::Ddr5, &[Maker::Klevv]), Memory::Ddr5);
    assert_eq!(f, detect::Families::default());
    // No Kingston reads on a DDR4 board that names Corsair too (question 36). On
    // DDR5 the Corsair chips sit elsewhere, but since wave 2 every filled slot
    // must name Kingston alone (question 42): this asserted Kingston on for the
    // DDR5 board before.
    let f = detect::families(&all, &board(Memory::Ddr4, &[Maker::Kingston, Maker::Corsair]), Memory::Ddr4);
    assert!(!f.kingston, "{f:?}");
    let f = detect::families(&all, &board(Memory::Ddr5, &[Maker::Kingston, Maker::Corsair]), Memory::Ddr5);
    assert!(!f.kingston, "{f:?}");
    let f = detect::families(&all, &board(Memory::Ddr5, &[Maker::Kingston, Maker::Kingston]), Memory::Ddr5);
    assert!(f.kingston && !f.hyperx, "{f:?}");
    let f = detect::families(
        &all,
        &board(Memory::Ddr4, &[Maker::TeamGroup]),
        Memory::Ddr4,
    );
    assert!(f.ene_ddr4 && f.power_on && f.ene_move && f.xtreem && !f.ene_ddr5 && !f.kingston);
    let f = detect::families(&all, &board(Memory::Ddr4, &[Maker::GSkill]), Memory::Ddr4);
    assert!(f.ene_ddr4 && !f.xtreem, "Xtreem only with TeamGroup");
    // Every switch off: nothing.
    let f = detect::families(
        &DramSettings::default(),
        &board(Memory::Ddr4, &[Maker::GSkill]),
        Memory::Ddr4,
    );
    assert_eq!(f, detect::Families::default());
    // The move only with its own switch and ENE DDR4 on.
    let only_move = settings(|s| s.ene_ddr4_move = true);
    assert!(
        !detect::families(
            &only_move,
            &board(Memory::Ddr4, &[Maker::GSkill]),
            Memory::Ddr4
        )
        .ene_move
    );
    // HyperX (question 44): every filled slot names Kingston alone on a DDR4
    // board, whatever the part number says. Before wave 2 it needed "HyperX" in
    // the maker or part number; the FURY kit below didn't get it then.
    let hx = Board {
        table: vec![Stick {
            part: "KF432C16BB/8".into(),
            ..table_stick(Memory::Ddr4, Maker::Kingston)
        }],
        files: Vec::new(),
        unread: Vec::new(),
    };
    let f = detect::families(&all, &hx, Memory::Ddr4);
    assert!(f.kingston && f.hyperx, "{f:?}");
    // A maker string that names someone else, "HyperX" included, beside Kingston's
    // id: not Kingston's alone (the careful side; HyperX is no maker id).
    let named = Board {
        table: vec![Stick {
            maker_text: true,
            ..hx.table[0].clone()
        }],
        files: Vec::new(),
        unread: Vec::new(),
    };
    let f = detect::families(&all, &named, Memory::Ddr4);
    assert!(!f.kingston && !f.hyperx, "{f:?}");
    assert!(
        !detect::families(&all, &board(Memory::Ddr5, &[Maker::Kingston]), Memory::Ddr5).hyperx,
        "DDR4 only"
    );
    assert!(
        !detect::families(&all, &board(Memory::Ddr4, &[Maker::Kingston, Maker::GSkill]), Memory::Ddr4).hyperx,
        "Kingston in every slot"
    );
}

#[test]
fn the_move_waits_for_a_table_of_ene_makers_only() {
    // (maker ids, maker strings, part numbers, whether the move may run). A
    // G.Skill and a TeamGroup stick allowed the move before the third check; now
    // it needs one kit (section 14, question 33).
    for (makers, by_text, parts, expect) in [
        (
            vec![Some(Maker::GSkill), Some(Maker::TeamGroup)],
            vec![None, None],
            vec!["KIT", "KIT"],
            false,
        ),
        (
            vec![Some(Maker::GSkill), Some(Maker::GSkill)],
            vec![None, None],
            vec!["F4-3600C16-8GTZR", " f4-3600c16-8gtzr "],
            true,
        ),
        (
            vec![Some(Maker::GSkill), Some(Maker::GSkill)],
            vec![None, None],
            vec!["F4-3600C16-8GTZR", "F4-3200C16-8GTZR"],
            false,
        ),
        (vec![Some(Maker::GSkill)], vec![None], vec![""], false),
        (vec![None], vec![Some(Maker::Geil)], vec!["KIT"], true),
        (vec![None], vec![Some(Maker::GSkill)], vec!["KIT"], false),
        (
            vec![Some(Maker::GSkill), Some(Maker::Kingston)],
            vec![None, None],
            vec!["KIT", "KIT"],
            false,
        ),
        (vec![Some(Maker::GSkill), None], vec![None, None], vec!["KIT", "KIT"], false),
    ] {
        let table: Vec<Stick> = makers
            .iter()
            .zip(&by_text)
            .zip(&parts)
            .map(|((id, text), part)| Stick {
                memory: Some(Memory::Ddr4),
                by_id: *id,
                by_text: *text,
                part: part.to_string(),
                ..Stick::default()
            })
            .collect();
        let b = Board {
            table,
            files: Vec::new(),
            unread: Vec::new(),
        };
        let on = settings(|s| {
            s.ene_ddr4 = true;
            s.ene_ddr4_move = true;
        });
        assert_eq!(
            detect::families(&on, &b, Memory::Ddr4).ene_move,
            expect,
            "{b:?}"
        );
    }
}

fn move_rig(slot: u8) -> (Rig, Dimms) {
    let rig = Rig::new();
    let dimms = Dimms::default();
    dimms.add(slot, "DIMM_LED-0102", 5);
    dimms.attach(&rig.mock);
    (rig, dimms)
}

fn wrote_to_0x77(rig: &Rig) -> bool {
    rig.mock
        .log()
        .iter()
        .any(|op| op.addr() == p::POWER_ON && op.is_write() && p::pointed(op).is_none())
}

#[test]
fn sticks_at_0x77_are_left_there_without_the_move_switch_or_with_other_makers() {
    let ene_only = settings(|s| s.ene_ddr4 = true);
    let with_move = settings(|s| {
        s.ene_ddr4 = true;
        s.ene_ddr4_move = true;
    });
    // Two kits of one maker: 0x77 is read, but nothing moves (section 14,
    // question 33). Before the third check this case was a board with a Kingston
    // stick, where nothing at all goes to 0x77 now (question 32, tested in
    // section_11_nothing_at_0x77_unless_every_slot_holds_an_ene_makers_stick).
    let mut two_kits = board(Memory::Ddr4, &[Maker::GSkill, Maker::GSkill]);
    two_kits.table[1].part = "OTHER-KIT".into();
    for (on, b, why) in [
        (&ene_only, board(Memory::Ddr4, &[Maker::GSkill]), "turn on"),
        (&with_move, two_kits, "one kit"),
    ] {
        let (mut rig, dimms) = move_rig(0);
        let found = rig.detect(on, &b);
        // The presence and signature reads only: not even a pointer write, which
        // would reach every stick waiting there.
        assert!(
            rig.mock
                .log()
                .iter()
                .all(|op| op.addr() != p::POWER_ON || !op.is_write()),
            "{:?}",
            rig.log()
        );
        assert_in_order(&rig.log(), &lines(&["RB 77", "R 77: A0", "R 77: AF"]));
        assert_eq!(dimms.addresses(), [0x77]);
        assert!(found.devices.is_empty(), "never driven at 0x77");
        assert!(
            found
                .notes
                .iter()
                .any(|n| n.contains("still at 0x77") && n.contains(why)),
            "{:?}",
            found.notes
        );
    }
}

#[test]
fn an_unknown_chip_at_0x77_is_never_moved() {
    for version in ["LED-0116", "AUMA0-E6K5-0104", ""] {
        let rig = Rig::new();
        let dimms = Dimms::default();
        dimms.add(0, version, 5);
        dimms.attach(&rig.mock);
        let mut rig = rig;
        let on = settings(|s| {
            s.ene_ddr4 = true;
            s.ene_ddr4_move = true;
        });
        let found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::GSkill]));
        assert!(!wrote_to_0x77(&rig), "{version}");
        assert_eq!(dimms.addresses(), [0x77]);
        assert!(found.devices.is_empty());
    }
    // A Crucial stick ("Micron") neither.
    let rig = Rig::new();
    let dimms = Dimms::default();
    let chip = dimms.add(0, "DIMM_LED-0102", 5);
    chip.state().regs[0x1030..0x1036].copy_from_slice(b"Micron");
    dimms.attach(&rig.mock);
    let mut rig = rig;
    let on = settings(|s| {
        s.ene_ddr4 = true;
        s.ene_ddr4_move = true;
    });
    let found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::GSkill]));
    assert!(!wrote_to_0x77(&rig));
    assert!(
        found.notes.iter().any(|n| n.contains("Micron")),
        "{:?}",
        found.notes
    );
}

#[test]
fn an_abandoned_mutex_stops_the_move_until_candela_restarts() {
    let (mut rig, dimms) = move_rig(0);
    rig.mock.abandon_mutex();
    let on = settings(|s| {
        s.ene_ddr4 = true;
        s.ene_ddr4_move = true;
    });
    let b = board(Memory::Ddr4, &[Maker::GSkill]);
    let found = rig.detect(&on, &b);
    assert!(!wrote_to_0x77(&rig));
    assert_eq!(dimms.addresses(), [0x77]);
    // The first read met the abandoned mutex; nothing new was probed after it.
    assert_eq!(rig.log(), ["RB 70"]);
    assert!(
        found
            .notes
            .iter()
            .any(|n| n.contains("ended while holding the SMBus mutex")),
        "{:?}",
        found.notes
    );
    // Later searches, even asked for: identity tests at known sticks only.
    rig.mock.take_log();
    rig.run.new_search_asked = true;
    let found = rig.detect(&on, &b);
    assert!(!wrote_to_0x77(&rig));
    assert!(
        rig.mock.log().is_empty(),
        "no stick was known, so nothing is read"
    );
    assert!(
        found
            .notes
            .iter()
            .any(|n| n.contains("ended while holding the SMBus mutex since Candela started")),
        "{:?}",
        found.notes
    );
}

#[test]
fn an_abandoned_mutex_spends_every_identity_mark() {
    let mut rig = Rig::new();
    rig.mock.attach(0x71, ene("DIMM_LED-0102", 5));
    let on = settings(|s| s.ene_ddr4 = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::GSkill]));
    let dev = &mut found.devices[0];
    dev.start().unwrap();
    dev.write_frame(&[rgb(1, 1, 1); 5]).unwrap();
    rig.mock.abandon_mutex();
    rig.mock.take_log();
    // The first hold of the frame met the abandoned mutex and wrote nothing; the
    // stick passed its identity test again, then the mode and the whole frame
    // went out.
    dev.write_frame(&[rgb(2, 2, 2); 5]).unwrap();
    let log = rig.take_log();
    assert_eq!(
        log[..g5(0x71).len()],
        g5(0x71),
        "nothing before the identity test"
    );
    let identity_end = log.iter().rposition(|l| l == "W 71: 00 1C 02").unwrap();
    assert_in_order(
        &log[identity_end..],
        &lines(&[
            "W 71: 00 80 20",
            "W 71: 01 01",
            "W 71: 00 80 00",
            "BW 71: 03 03 02 02 02",
            "W 71: 00 80 0C",
        ]),
    );
    // Later frames need nothing more.
    dev.write_frame(&[rgb(3, 3, 3); 5]).unwrap();
    assert_eq!(rig.take_log().len(), 10);
}

#[test]
fn a_start_that_meets_an_abandoned_mutex_tests_the_identity_first() {
    let mut rig = Rig::new();
    let chip = ene("DIMM_LED-0102", 5);
    rig.mock.attach(0x71, chip.clone());
    let on = settings(|s| s.ene_ddr4 = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::GSkill]));
    let dev = &mut found.devices[0];
    rig.mock.take_log();
    rig.mock.abandon_mutex();
    dev.start().unwrap();
    let log = rig.take_log();
    assert_eq!(
        log[..g5(0x71).len()],
        g5(0x71),
        "nothing written before the identity test"
    );
    assert_in_order(
        &log,
        &lines(&[
            "W 71: 00 1C 02",
            "W 71: 00 80 20",
            "W 71: 01 01",
            "W 71: 00 80 A0",
            "W 71: 01 01",
        ]),
    );
    assert_eq!(chip.reg(p::DIRECT_MODE), 1);
}

#[test]
fn after_an_abandoned_mutex_the_hand_back_waits_for_the_identity_test() {
    let mut rig = Rig::new();
    let chip = ene("DIMM_LED-0102", 5);
    rig.mock.attach(0x71, chip.clone());
    let other = ene("DIMM_LED-0102", 5);
    rig.mock.attach(0x72, other.clone());
    let on = settings(|s| s.ene_ddr4 = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::GSkill]));
    assert_eq!(found.devices.len(), 2);
    for dev in &mut found.devices {
        dev.start().unwrap();
    }
    // The other stick's frame meets the abandoned mutex: this one's mark is spent.
    rig.mock.abandon_mutex();
    found.devices[1].write_frame(&[rgb(1, 1, 1); 5]).unwrap();
    rig.mock.take_log();
    found.devices[0].stop().unwrap();
    let log = rig.take_log();
    assert_eq!(
        log[..g5(0x71).len()],
        g5(0x71),
        "the identity test before the hand-back"
    );
    assert_in_order(
        &log,
        &lines(&[
            "W 71: 00 80 20",
            "W 71: 01 00",
            "W 71: 00 80 A0",
            "W 71: 01 01",
        ]),
    );
    assert_eq!(chip.reg(p::DIRECT_MODE), 0, "handed back");
    // A stick that no longer passes its identity test isn't written to. (The
    // first stick's start meets the next abandoned mutex.)
    other.state().regs[0x1C02] = 9;
    rig.mock.abandon_mutex();
    assert!(found.devices[0].start().is_ok());
    rig.mock.take_log();
    assert!(found.devices[1].stop().is_err());
    assert!(
        rig.mock
            .log()
            .iter()
            .all(|op| !op.is_write() || p::pointed(op).is_some()),
        "{:?}",
        rig.log()
    );
    assert_eq!(other.reg(p::DIRECT_MODE), 1, "left as it was");
}

#[test]
fn after_a_wake_up_sticks_are_identified_again_before_any_write() {
    let mut rig = Rig::new();
    let chip = ene("DIMM_LED-0102", 5);
    rig.mock.attach(0x71, chip.clone());
    let on = settings(|s| s.ene_ddr4 = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::GSkill]));
    let dev = &mut found.devices[0];
    dev.start().unwrap();
    dev.write_frame(&[rgb(1, 1, 1); 5]).unwrap();
    rig.mock.take_log();
    // The worker after a wake-up: stop, then start.
    rig.run.woke(Instant::now());
    dev.stop().unwrap();
    assert!(
        rig.take_log().is_empty(),
        "no hand-back before the identity test passed again"
    );
    assert_eq!(chip.reg(p::DIRECT_MODE), 1, "the stick kept its colours");
    dev.start().unwrap();
    let log = rig.log();
    assert_in_order(&log, &g5(0x71));
    assert_in_order(
        &log,
        &lines(&["W 71: 00 1C 02", "W 71: 00 80 20", "W 71: 01 01"]),
    );
    // A stick that answers differently now is left alone.
    rig.run.woke(Instant::now());
    dev.stop().unwrap();
    chip.state().regs[0x1C02] = 4;
    assert!(dev.start().is_err());
    rig.mock.take_log();
    assert!(dev.write_frame(&[rgb(1, 1, 1); 5]).is_err());
    assert!(
        rig.mock
            .log()
            .iter()
            .all(|op| !op.is_write() || p::pointed(op).is_some())
    );
}

#[test]
fn after_a_wake_up_the_move_waits_for_a_search_the_user_asks_for() {
    let on = settings(|s| {
        s.ene_ddr4 = true;
        s.ene_ddr4_move = true;
    });
    let b = board(Memory::Ddr4, &[Maker::GSkill]);
    let woke = Instant::now();
    // Asked for, but too soon; then not asked for; then asked for, later.
    let (mut rig, dimms) = move_rig(0);
    rig.run.woke(woke);
    rig.run.new_search_asked = true;
    let found = rig.detect_at(&on, &b, alone(), woke + Duration::from_secs(10));
    assert!(!wrote_to_0x77(&rig));
    assert!(
        found.notes.iter().any(|n| n.contains("woke from sleep")),
        "{:?}",
        found.notes
    );
    let found = rig.detect_at(&on, &b, alone(), woke + Duration::from_secs(60));
    assert!(!wrote_to_0x77(&rig));
    assert!(
        found.notes.iter().all(|n| !n.contains("woke from sleep")),
        "known sticks only: no search"
    );
    rig.run.new_search_asked = true;
    rig.detect_at(&on, &b, alone(), woke + Duration::from_secs(60));
    assert!(wrote_to_0x77(&rig));
    assert_eq!(dimms.addresses(), [0x70]);
}

#[test]
fn a_search_runs_at_start_when_a_family_is_turned_on_and_when_asked() {
    let mut rig = Rig::new();
    rig.mock.attach(0x71, ene("DIMM_LED-0102", 5));
    rig.mock.attach(0x39, SimXtreem::new());
    let b = board(Memory::Ddr4, &[Maker::GSkill, Maker::TeamGroup]);
    let ene_only = settings(|s| s.ene_ddr4 = true);
    let found = rig.detect(&ene_only, &b);
    assert_eq!(found.devices.len(), 1);
    assert!(rig.take_log().contains(&"RB 70".to_string()), "a search");
    // The same switches again: only the stick found is tested again.
    let found = rig.detect(&ene_only, &b);
    assert_eq!(found.devices.len(), 1);
    let log = rig.take_log();
    assert!(
        log.iter()
            .all(|l| l.contains(" 71") || l.starts_with("RB 71")),
        "{log:?}"
    );
    // A family turned on: a search.
    let both = settings(|s| {
        s.ene_ddr4 = true;
        s.xtreem = true;
    });
    let found = rig.detect(&both, &b);
    assert_eq!(found.devices.len(), 2);
    assert!(rig.take_log().contains(&"RB 70".to_string()));
    // A family turned off: its sticks are gone, nothing new is searched.
    let found = rig.detect(&ene_only, &b);
    assert_eq!(found.devices.len(), 1);
    assert!(!rig.take_log().contains(&"RB 70".to_string()));
    // Asked for: a search.
    ask_new_search_on(&mut rig.run);
    rig.detect(&ene_only, &b);
    assert!(rig.take_log().contains(&"RB 70".to_string()));
}

fn ask_new_search_on(run: &mut Run) {
    run.new_search_asked = true;
}

/// Third part of the boot memo's fix, decision 3: what a later search in the same
/// boot says about the ENE DDR5 search.
const ALREADY_RAN: &str = "Memory stick lighting: the search for ENE DDR5 sticks already ran since the PC last \
                           restarted; Candela only tested the sticks it found then. To search again, restart the PC.";

#[test]
fn ddr5_searches_run_once_per_boot() {
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    rig.mock.attach(0x53, hub(0x00));
    rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
    rig.mock.attach(0x73, ene("AUDA0-E6K5-0101", 8));
    let b = board(Memory::Ddr5, &[Maker::GSkill, Maker::GSkill]);
    let on = settings(|s| s.ene_ddr5 = true);
    let found = rig.detect(&on, &b);
    assert_eq!(found.devices.len(), 2, "{:?}", found.notes);
    let memo = rig.run.boot.memo.clone().unwrap();
    assert_eq!(memo.slots, Some(vec![1, 3]));
    assert!(memo.ene_searched);
    assert_eq!(memo.ene, [1, 3]);
    rig.mock.take_log();

    // Asked for again in the same boot: no hub reads, only the sticks found. Every
    // stick answered, so nothing is said of the search that ran (fourth part, point 5).
    rig.run.new_search_asked = true;
    let found = rig.detect(&on, &b);
    assert_eq!(found.devices.len(), 2);
    let log = rig.take_log();
    assert!(
        log.iter().all(|l| l.contains(" 71") || l.contains(" 73")),
        "{log:?}"
    );
    assert!(found.notes.iter().all(|n| n != ALREADY_RAN), "{:?}", found.notes);
    assert!(
        found.notes.iter().all(|n| !n.contains("shut down") && !n.contains("ask for a search")),
        "{:?}",
        found.notes
    );

    // The service restarts in the same boot: the memo it kept, no new search.
    let mut again = Rig {
        run: Run {
            gap: Duration::ZERO,
            ..Run::default()
        },
        ..Rig::new()
    };
    again.run.boot.memo = Some(memo.clone());
    for (addr, chip) in [
        (0x71, ene("AUDA0-E6K5-0101", 8)),
        (0x73, ene("AUDA0-E6K5-0101", 8)),
    ] {
        again.mock.attach(addr, chip);
    }
    let found = again.detect(&on, &b);
    assert_eq!(found.devices.len(), 2);
    assert!(
        again
            .log()
            .iter()
            .all(|l| l.contains(" 71") || l.contains(" 73"))
    );
    // Nobody asked for a search: a start of the service says nothing of the one that
    // ran (with Fast Startup that would be a note after every start of the PC).
    assert!(found.notes.iter().all(|n| !n.contains("already ran")), "{:?}", found.notes);

    // A family turned on later in the boot searches once, with the slots known.
    let mut later = Rig {
        run: Run {
            gap: Duration::ZERO,
            ..Run::default()
        },
        ..Rig::new()
    };
    later.run.boot.memo = Some(BootMemo {
        slots: Some(vec![1]),
        kingston_searched: true,
        ..BootMemo::default()
    });
    later.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
    let found = later.detect(&on, &b);
    assert_eq!(found.devices.len(), 1);
    assert!(
        later.log().iter().all(|l| !l.starts_with("R 5")),
        "no hub reads"
    );
    assert!(later.run.boot.memo.as_ref().unwrap().ene_searched);
}

/// A stand-in for the service's comparison of two boots for a memo file (its own,
/// `same_memo_boot`, is tested in the daemon: Linux's boot id, and the time the PC
/// started or the file was last written for a file without one): the same value is
/// the same boot, `null` can't be told.
fn same_value(kept: &serde_json::Value, _written: Option<SystemTime>, now: &serde_json::Value) -> Option<bool> {
    if kept.is_null() || now.is_null() {
        None
    } else {
        Some(kept == now)
    }
}

/// This boot as the service hands it in, compared with [`same_value`].
fn memo_boot(now: serde_json::Value) -> MemoBoot {
    MemoBoot {
        now,
        same: same_value,
    }
}

#[test]
fn a_kept_memo_counts_only_for_its_own_boot() {
    let memo = BootMemo {
        ene_searched: true,
        ene: vec![1],
        ..BootMemo::default()
    };
    let file = |boot: serde_json::Value| MemoFile {
        boot,
        ddr5: memo.clone(),
    };
    let (a, b) = (
        serde_json::json!({"started_ms": 1_000_000, "session": "a"}),
        serde_json::json!({"started_ms": 1_000_000, "session": "b"}),
    );
    // The service's comparison decides, the kept boot first.
    assert_eq!(
        this_boot(file(a.clone()), None, &memo_boot(a.clone())),
        Some(memo.clone())
    );
    assert_eq!(this_boot(file(a.clone()), None, &memo_boot(b.clone())), None);
    assert_eq!(
        MemoBoot {
            now: b.clone(),
            same: |kept, _, _| Some(kept["session"] == "a"),
        }
        .is(&a, None),
        Some(true)
    );
    // A boot that can't be told apart counts as this one.
    assert_eq!(
        this_boot(file(serde_json::Value::Null), None, &memo_boot(a.clone())),
        Some(memo.clone())
    );
    // The file's form: the service's value, whole.
    let json = serde_json::to_string(&file(a.clone())).unwrap();
    let back: MemoFile = serde_json::from_str(&json).unwrap();
    assert_eq!(back.ddr5, memo);
    assert_eq!(back.boot, a);
}

/// A stand-in for the memo's comparison by the time the PC started alone (the
/// service's own, `same_memo_boot`, is tested in the daemon): `None` without one.
fn same_start_time(kept: &serde_json::Value, _written: Option<SystemTime>, now: &serde_json::Value) -> Option<bool> {
    Some(kept.get("started_ms")?.as_u64()? == now.get("started_ms")?.as_u64()?)
}

/// A memo file in a folder of its own, written as `text`: its path.
fn memo_file(name: &str, text: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("candela-memo-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(MEMO_FILE);
    std::fs::write(&path, text).unwrap();
    path
}

/// The memo file at `path` as the place of a memo, with this boot (`now`) told by
/// the time the PC started ([`same_start_time`]).
fn file_at(path: &Path, now: &serde_json::Value) -> MemoPlace {
    MemoPlace::File {
        dir: path.parent().unwrap().to_path_buf(),
        boot: MemoBoot {
            now: now.clone(),
            same: same_start_time,
        },
    }
}

/// The memo's file on disk (Linux). One of the older form (the boot's id and start
/// time only) still reads, and its boot goes to the service's comparison as it is;
/// the memo counts only when that says this boot, so otherwise a search runs. One the
/// comparison says is this boot's isn't written again (third part, decision 4: the
/// time the PC started differs by a few ms between readings). A file that doesn't
/// parse is no memo; a write that fails is logged once, and the memo lives in memory.
#[test]
fn a_memo_file_counts_by_the_services_comparison() {
    let older = serde_json::json!({"started_ms": 1_000_000});
    let text =
        serde_json::json!({"boot": older, "ddr5": {"slots": [1], "ene_searched": true, "ene": [1]}}).to_string();
    let path = memo_file("kept", &text);
    let detect = |now: &serde_json::Value| {
        let mut rig = Rig::new();
        rig.run.boot.place = Some(file_at(&path, now));
        rig.mock.attach(0x51, hub(0x00));
        rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
        let on = settings(|s| s.ene_ddr5 = true);
        let found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::GSkill]));
        assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
        rig.take_log()
    };
    let kept = || serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).unwrap()).unwrap();
    // This boot's, as the comparison says: no hub reads, the stick known, and the
    // file as it was.
    let now = serde_json::json!({"started_ms": 1_000_000, "session": "b"});
    let log = detect(&now);
    assert!(log.iter().all(|l| !l.starts_with("R 5")), "{log:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "not written again");
    // Another boot's: the search runs, and its memo is kept with this boot, written
    // whole into a file of the write's own, which then took its place: nothing is
    // left beside it.
    let other = serde_json::json!({"started_ms": 2_000_000});
    let log = detect(&other);
    assert!(log.iter().any(|l| l.starts_with("R 51")), "{log:?}");
    assert_eq!(kept()["boot"], other);
    assert_eq!(kept()["ddr5"]["ene"], serde_json::json!([1]));
    let beside = || std::fs::read_dir(path.parent().unwrap()).unwrap().count() - 1;
    assert_eq!(beside(), 0);
    // A write cut short left half a file beside the memo: the memo still counts, and
    // the next write doesn't go through it.
    let half = path.with_file_name(format!(".{MEMO_FILE}.1-1.tmp"));
    std::fs::write(&half, b"{\"boot\": ").unwrap();
    let log = detect(&other);
    assert!(log.iter().all(|l| !l.starts_with("R 5")), "{log:?}");
    let third = serde_json::json!({"started_ms": 3_000_000});
    detect(&third);
    assert_eq!(kept()["boot"], third);
    assert_eq!(std::fs::read(&half).unwrap(), b"{\"boot\": ");
    assert_eq!(beside(), 1);
    // A file that doesn't parse: no memo.
    std::fs::write(&path, b"{\"boot\": ").unwrap();
    let mut keeper = BootKeeper {
        place: Some(MemoPlace::File {
            dir: path.parent().unwrap().to_path_buf(),
            boot: memo_boot(serde_json::Value::Null),
        }),
        ..BootKeeper::default()
    };
    assert_eq!(keeper.load(), None);
    // A write that fails: logged once, and the memo lives in memory.
    let memo = BootMemo {
        slots: Some(vec![1]),
        ..BootMemo::default()
    };
    // (Its folder can't be made: a file has that name.)
    let dir = path.parent().unwrap();
    std::fs::write(dir.join("a-file"), b"").unwrap();
    let mut keeper = BootKeeper {
        place: Some(file_at(&dir.join("a-file").join(MEMO_FILE), &now)),
        ..BootKeeper::default()
    };
    keeper.store(memo.clone());
    assert!(keeper.warned);
    assert_eq!(keeper.load(), Some(memo));
    let _ = std::fs::remove_dir_all(dir);
}

/// A memo whose boot can't be told is this boot's (fewer searches), also at a search
/// the user asked for: the keeper doesn't look at that (fourth part, point 7). Taken,
/// it is written again with this boot's value, so it is this boot's from then on and
/// ends with it.
#[test]
fn a_memo_whose_boot_cant_be_told_is_kept_with_this_boot() {
    let text = serde_json::json!({"boot": {}, "ddr5": {"slots": [1]}}).to_string();
    let path = memo_file("untold", &text);
    let keeper = |now: serde_json::Value| BootKeeper {
        place: Some(file_at(&path, &now)),
        ..BootKeeper::default()
    };
    let now = serde_json::json!({"started_ms": 1_000_000, "session": "b"});
    let memo = keeper(now.clone()).load().expect("this boot's");
    assert_eq!(memo.slots, Some(vec![1]));
    let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(kept["boot"], now);
    // From then on another boot doesn't take it.
    let other = serde_json::json!({"started_ms": 2_000_000});
    assert_eq!(keeper(other).load(), None);
    // The service's first search is one the user asked for: the memo counts all the
    // same, so the slots aren't searched again.
    std::fs::write(&path, &text).unwrap();
    let mut rig = Rig::new();
    rig.run.boot.place = Some(file_at(&path, &now));
    rig.run.new_search_asked = true;
    rig.mock.attach(0x51, hub(0x00));
    rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
    let found = rig.detect(&settings(|s| s.ene_ddr5 = true), &board(Memory::Ddr5, &[Maker::GSkill]));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert!(rig.log().iter().all(|l| !l.starts_with("R 5")), "{:?}", rig.log());
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// A stand-in for the service's comparison by the time a memo file was last written
/// (its own, `same_memo_boot`, also goes by the time the PC started, and is tested in
/// the daemon): the file is this boot's when it was written at or after this boot's
/// start; without that time it can't be told.
fn written_since_start(_kept: &serde_json::Value, written: Option<SystemTime>, now: &serde_json::Value) -> Option<bool> {
    let start = now.get("started_ms")?.as_u64()?;
    let written = written?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
    Some(written >= u128::from(start))
}

/// Fourth part of the boot memo's fix, point 1: the time a memo file was last written
/// reaches the service's comparison, for the file next to the settings and for an
/// older version's file taken over. The clock moved by a minute: a file written after
/// this boot's start is taken, one written before it isn't.
#[test]
fn a_memo_files_last_write_reaches_the_services_comparison() {
    static TEXT: Mutex<Option<String>> = Mutex::new(None);
    fn read() -> Option<String> {
        TEXT.lock().unwrap().clone()
    }
    fn write(text: &str) -> std::io::Result<()> {
        *TEXT.lock().unwrap() = Some(text.to_string());
        Ok(())
    }
    let text = serde_json::json!({"boot": {"started_ms": 1_000_000}, "ddr5": {"slots": [1]}}).to_string();
    let path = memo_file("written", &text);
    let dir = path.parent().unwrap().to_path_buf();
    let written_at = |ms: u64| {
        std::fs::write(&path, &text).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_millis(ms))
            .unwrap();
    };
    let boot = MemoBoot {
        now: serde_json::json!({"started_ms": 1_060_000}),
        same: written_since_start,
    };
    // The file next to the settings.
    let file = || BootKeeper {
        place: Some(MemoPlace::File {
            dir: dir.clone(),
            boot: boot.clone(),
        }),
        ..BootKeeper::default()
    };
    written_at(1_070_000);
    assert_eq!(file().load().and_then(|m| m.slots), Some(vec![1]), "written after this boot's start");
    written_at(1_050_000);
    assert_eq!(file().load(), None, "written before it");
    // An older version's file, taken over.
    let store = || BootKeeper {
        place: Some(MemoPlace::Store {
            read,
            write,
            older: Some((dir.clone(), boot.clone())),
        }),
        ..BootKeeper::default()
    };
    written_at(1_070_000);
    assert_eq!(store().load().and_then(|m| m.slots), Some(vec![1]), "written after this boot's start");
    assert!(!path.exists());
    *TEXT.lock().unwrap() = None;
    written_at(1_050_000);
    assert_eq!(store().load(), None, "written before it");
    assert!(!path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Third part of the boot memo's fix, decision 1: on Windows the memo lives in a
/// store that ends with the boot and every account's service reads (the machine's
/// registry key in memory): what it holds is this boot's, with nothing compared. A
/// value that doesn't parse is no memo: the search runs and stores a new one. A write
/// that fails is logged once, and the memo lives in memory.
#[test]
fn the_store_holds_this_boots_memo_for_every_service_with_nothing_compared() {
    static TEXT: Mutex<Option<String>> = Mutex::new(None);
    static REFUSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    fn read() -> Option<String> {
        TEXT.lock().unwrap().clone()
    }
    fn write(text: &str) -> std::io::Result<()> {
        if REFUSE.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("refused"));
        }
        *TEXT.lock().unwrap() = Some(text.to_string());
        Ok(())
    }
    let store = || MemoPlace::Store {
        read,
        write,
        older: None,
    };
    let detect = || {
        let mut rig = Rig::new();
        rig.run.boot.place = Some(store());
        rig.mock.attach(0x51, hub(0x00));
        rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
        let found = rig.detect(&settings(|s| s.ene_ddr5 = true), &board(Memory::Ddr5, &[Maker::GSkill]));
        assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
        rig.take_log()
    };
    // The first service of the boot searches and keeps what it did in the store.
    let log = detect();
    assert!(log.iter().any(|l| l.starts_with("R 51")), "{log:?}");
    let kept: BootMemo = serde_json::from_str(&read().unwrap()).unwrap();
    assert!(kept.ene_searched && !kept.ene_unfinished);
    assert_eq!(kept.ene, [1]);
    // A later one in the same boot (the service restarted, another account's): no
    // search, only the stick found.
    let log = detect();
    assert!(log.iter().all(|l| !l.starts_with("R 5")), "{log:?}");
    // A value that doesn't parse: no memo; the search runs and stores a new one.
    *TEXT.lock().unwrap() = Some("{\"ene\": ".into());
    let log = detect();
    assert!(log.iter().any(|l| l.starts_with("R 51")), "{log:?}");
    assert_eq!(serde_json::from_str::<BootMemo>(&read().unwrap()).unwrap(), kept);
    // A write that fails: logged once, and the memo lives in memory.
    *TEXT.lock().unwrap() = None;
    REFUSE.store(true, Ordering::SeqCst);
    let mut keeper = BootKeeper {
        place: Some(store()),
        ..BootKeeper::default()
    };
    keeper.store(kept.clone());
    assert!(keeper.warned);
    assert_eq!(keeper.load(), Some(kept));
    assert_eq!(read(), None);
}

/// Third part of the boot memo's fix, decision 1: at the first load, while the store
/// has no memo, the file an older version kept next to the settings is taken over.
/// Its memo counts as the file's comparison says (or when its boot can't be told),
/// goes into the store, and the file is removed, taken or not. Later loads of the same
/// service don't look for it, and while the store has a memo the file is neither read
/// nor removed.
#[test]
fn an_older_versions_file_is_taken_over_once_and_removed() {
    static TEXT: Mutex<Option<String>> = Mutex::new(None);
    fn read() -> Option<String> {
        TEXT.lock().unwrap().clone()
    }
    fn write(text: &str) -> std::io::Result<()> {
        *TEXT.lock().unwrap() = Some(text.to_string());
        Ok(())
    }
    // As 0.1.19-beta.25 to 0.2.0-beta.3 wrote it on Windows.
    let published = |started_ms: u64| {
        serde_json::json!({"boot": {"started_ms": started_ms}, "ddr5": {"slots": [1], "ene_searched": true, "ene": [1]}})
            .to_string()
    };
    let path = memo_file("older", &published(1_000_000));
    let now = serde_json::json!({"started_ms": 1_000_000, "session": "s"});
    let keeper = || BootKeeper {
        place: Some(MemoPlace::Store {
            read,
            write,
            older: Some((
                path.parent().unwrap().to_path_buf(),
                MemoBoot {
                    now: now.clone(),
                    same: same_start_time,
                },
            )),
        }),
        ..BootKeeper::default()
    };
    // This boot's: taken, into the store, the file removed.
    let memo = keeper().load().expect("this boot's");
    assert_eq!((memo.ene_searched, memo.ene.clone()), (true, vec![1]));
    assert_eq!(serde_json::from_str::<BootMemo>(&read().unwrap()).unwrap(), memo);
    assert!(!path.exists());
    // Another boot's: not taken, but removed; nothing stored, so the search runs.
    *TEXT.lock().unwrap() = None;
    std::fs::write(&path, published(2_000_000)).unwrap();
    assert_eq!(keeper().load(), None);
    assert!(!path.exists());
    assert_eq!(read(), None);
    // Its boot can't be told: taken, into the store, removed.
    let untold = serde_json::json!({"boot": {}, "ddr5": {"slots": [2]}}).to_string();
    std::fs::write(&path, &untold).unwrap();
    assert_eq!(keeper().load().unwrap().slots, Some(vec![2]));
    assert!(!path.exists());
    assert_eq!(serde_json::from_str::<BootMemo>(&read().unwrap()).unwrap().slots, Some(vec![2]));
    // At the first load only: a file that turns up later isn't looked at.
    *TEXT.lock().unwrap() = None;
    let mut first = keeper();
    assert_eq!(first.load(), None);
    std::fs::write(&path, published(1_000_000)).unwrap();
    assert_eq!(first.load(), None);
    assert!(path.exists());
    // The store has a memo: the file is neither read nor removed.
    let stored = BootMemo {
        kingston_searched: true,
        ..BootMemo::default()
    };
    *TEXT.lock().unwrap() = Some(serde_json::to_string(&stored).unwrap());
    assert_eq!(keeper().load(), Some(stored));
    assert!(path.exists());
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// Fourth part of the boot memo's fix, point 2: an older version's file is removed
/// only once a memo reached the store. When the store's write fails, the memo lives
/// in this service's memory and the file stays, so the next start takes it over
/// again; a later write of the same service that succeeds removes it. A file that
/// isn't taken (another boot's, one that doesn't parse) is removed at once, whatever
/// the store does.
#[test]
fn an_older_versions_file_stays_until_its_memo_reached_the_store() {
    static TEXT: Mutex<Option<String>> = Mutex::new(None);
    static REFUSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    fn read() -> Option<String> {
        TEXT.lock().unwrap().clone()
    }
    fn write(text: &str) -> std::io::Result<()> {
        if REFUSE.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("refused"));
        }
        *TEXT.lock().unwrap() = Some(text.to_string());
        Ok(())
    }
    let published = |started_ms: u64| {
        serde_json::json!({"boot": {"started_ms": started_ms}, "ddr5": {"slots": [1], "ene_searched": true, "ene": [1]}})
            .to_string()
    };
    let path = memo_file("stays", &published(1_000_000));
    let keeper = || BootKeeper {
        place: Some(MemoPlace::Store {
            read,
            write,
            older: Some((
                path.parent().unwrap().to_path_buf(),
                MemoBoot {
                    now: serde_json::json!({"started_ms": 1_000_000}),
                    same: same_start_time,
                },
            )),
        }),
        ..BootKeeper::default()
    };
    // The store refuses the write: the memo lives in memory, and the file stays.
    REFUSE.store(true, Ordering::SeqCst);
    let mut first = keeper();
    let memo = first.load().expect("this boot's");
    assert!(first.warned);
    assert_eq!(read(), None);
    assert!(path.exists());
    // The next start takes it over again, and removes it once it is in the store.
    REFUSE.store(false, Ordering::SeqCst);
    assert_eq!(keeper().load(), Some(memo.clone()));
    assert_eq!(serde_json::from_str::<BootMemo>(&read().unwrap()).unwrap(), memo);
    assert!(!path.exists());
    // A later write of the service that took it over, once the store takes it.
    *TEXT.lock().unwrap() = None;
    std::fs::write(&path, published(1_000_000)).unwrap();
    REFUSE.store(true, Ordering::SeqCst);
    let mut first = keeper();
    first.load().expect("this boot's");
    assert!(path.exists());
    REFUSE.store(false, Ordering::SeqCst);
    first.store(BootMemo {
        kingston_searched: true,
        ..memo.clone()
    });
    assert!(read().is_some());
    assert!(!path.exists());
    // Files that aren't taken: removed at once, also while the store refuses writes.
    *TEXT.lock().unwrap() = None;
    REFUSE.store(true, Ordering::SeqCst);
    for text in [published(2_000_000), "{\"boot\": ".to_string()] {
        std::fs::write(&path, &text).unwrap();
        assert_eq!(keeper().load(), None, "{text}");
        assert!(!path.exists(), "{text}");
    }
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// Fourth part of the boot memo's fix, point 6: what an older version's file brings
/// into the store, which every account's service reads: its flags and its slot lists,
/// each slot one of 0 to 7 and each family's list within the filled slots where those
/// are known; never its notes, text any program of that account could have put there.
#[test]
fn an_older_versions_file_brings_only_its_numbers_into_the_store() {
    static TEXT: Mutex<Option<String>> = Mutex::new(None);
    fn read() -> Option<String> {
        TEXT.lock().unwrap().clone()
    }
    fn write(text: &str) -> std::io::Result<()> {
        *TEXT.lock().unwrap() = Some(text.to_string());
        Ok(())
    }
    let now = serde_json::json!({"started_ms": 1_000_000});
    let path = memo_file("numbers", "");
    let keeper = || BootKeeper {
        place: Some(MemoPlace::Store {
            read,
            write,
            older: Some((path.parent().unwrap().to_path_buf(), memo_boot(now.clone()))),
        }),
        ..BootKeeper::default()
    };
    let planted = serde_json::json!({"boot": now, "ddr5": {
        "slots": [3, 1, 9, 3, 200], "slots_unfinished": true,
        "ene_searched": true, "ene": [1, 2, 3, 8], "ene_unfinished": true,
        "kingston_searched": true, "kingston": [3, 5, 7], "kingston_unfinished": true,
        "kingston_notes": ["Memory stick lighting: whatever another program wrote."],
    }});
    std::fs::write(&path, planted.to_string()).unwrap();
    let taken = keeper().load().expect("this boot's");
    let numbers = BootMemo {
        slots: Some(vec![1, 3]),
        slots_unfinished: true,
        ene_searched: true,
        ene: vec![1, 3],
        ene_unfinished: true,
        kingston_searched: true,
        kingston: vec![3],
        kingston_notes: Vec::new(),
        kingston_unfinished: true,
    };
    assert_eq!(taken, numbers);
    assert_eq!(serde_json::from_str::<BootMemo>(&read().unwrap()).unwrap(), numbers);
    // Without slots: each list within 0 to 7.
    *TEXT.lock().unwrap() = None;
    let planted = serde_json::json!({"boot": now, "ddr5": {"ene_searched": true, "ene": [9, 1, 1]}});
    std::fs::write(&path, planted.to_string()).unwrap();
    let taken = keeper().load().expect("this boot's");
    assert_eq!((taken.slots, taken.ene), (None, vec![1]));
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// Third part of the boot memo's fix, decision 6: the memo's file is written through
/// Candela's own writer of whole files, which puts a new file in its place, so a
/// hard link to the old file keeps the old bytes (a write into the file itself, as
/// `std::fs::write` does, would change them).
#[cfg(unix)]
#[test]
fn the_memo_file_is_written_through_candelas_writer() {
    let now = serde_json::json!({"started_ms": 1_000_000});
    let path = memo_file("writer", &serde_json::json!({"boot": now, "ddr5": {}}).to_string());
    let linked = path.with_file_name("linked");
    std::fs::hard_link(&path, &linked).unwrap();
    let before = std::fs::read(&linked).unwrap();
    let mut keeper = BootKeeper {
        place: Some(file_at(&path, &now)),
        ..BootKeeper::default()
    };
    keeper.store(BootMemo {
        ene_searched: true,
        ..BootMemo::default()
    });
    assert!(!keeper.warned);
    assert_eq!(std::fs::read(&linked).unwrap(), before, "the old file kept its bytes");
    let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(kept["ddr5"]["ene_searched"], true);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

/// Third part of the boot memo's fix, decision 6, and the fourth part's point 6: an
/// older version's file is read and removed through Candela's own helpers, which,
/// while the service has administrator rights (links refused), read and remove
/// nothing through a link in its folder's place (as `std::fs::read` and
/// `std::fs::remove_file` would: the file the link leads to). Such a file isn't taken.
#[cfg(unix)]
#[test]
fn an_older_versions_file_is_removed_through_candelas_remover() {
    static TEXT: Mutex<Option<String>> = Mutex::new(None);
    fn read() -> Option<String> {
        TEXT.lock().unwrap().clone()
    }
    fn write(text: &str) -> std::io::Result<()> {
        *TEXT.lock().unwrap() = Some(text.to_string());
        Ok(())
    }
    /// Links are followed again, also when the test fails.
    struct FollowLinks;
    impl Drop for FollowLinks {
        fn drop(&mut self) {
            candela_core::files::refuse_links(false);
        }
    }
    let now = serde_json::json!({"started_ms": 1_000_000});
    let path = memo_file("remover", &serde_json::json!({"boot": now, "ddr5": {"slots": [1]}}).to_string());
    let folder = path.parent().unwrap();
    let link = folder.with_file_name(format!("{}-link", folder.file_name().unwrap().to_string_lossy()));
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(folder, &link).unwrap();
    let mut keeper = BootKeeper {
        place: Some(MemoPlace::Store {
            read,
            write,
            older: Some((link.clone(), memo_boot(now.clone()))),
        }),
        ..BootKeeper::default()
    };
    let refusing = FollowLinks;
    candela_core::files::refuse_links(true);
    let memo = keeper.load();
    drop(refusing);
    assert_eq!(memo, None, "not taken through the link");
    assert_eq!(read(), None);
    assert!(path.exists(), "nothing removed through the link");
    let _ = std::fs::remove_file(&link);
    let _ = std::fs::remove_dir_all(folder);
}

/// The note when the memory table no longer lets ENE DDR5 sticks be looked for.
const MIXED_KIT: &str = "Memory stick lighting: not every stick in the memory table is G.Skill, so ENE DDR5 sticks \
                         aren't looked for (a mixed kit is left alone).";

/// A DDR5 stick as the kernel's SPD file at `spd` tells it.
fn ddr5_file(spd: u8, maker: Maker) -> Stick {
    Stick {
        memory: Some(Memory::Ddr5),
        by_id: Some(maker),
        spd: Some(spd),
        module_type: Some(0x02),
        ..Stick::default()
    }
}

/// Third part of the boot memo's fix, decision 2 (the reviewer's case): this boot's
/// memo says ENE DDR5 sticks were found at HIDs 1 and 3, and the memory table now
/// names a Corsair stick too (a stick changed in a shutdown with Fast Startup, which
/// keeps the memo). By 7.1.4 nothing is read at 0x73, nor at 0x71, and the mixed-kit
/// note shows. Where the kernel's file names G.Skill for HID 1, 0x71 is read again;
/// where the kernel's files list the filled slots, only those.
#[test]
fn a_stored_ene_ddr5_stick_is_tested_again_only_where_a_search_now_may_look() {
    let memo = BootMemo {
        slots: Some(vec![1, 3]),
        ene_searched: true,
        ene: vec![1, 3],
        ..BootMemo::default()
    };
    let on = settings(|s| s.ene_ddr5 = true);
    let detect = |b: &Board| {
        let mut rig = Rig::new();
        rig.run.boot.memo = Some(memo.clone());
        rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
        rig.mock.attach(0x73, ene("AUDA0-E6K5-0101", 8));
        let found = rig.detect(&on, b);
        (found, rig.take_log())
    };
    let at = |log: &[String], addr: &str| log.iter().any(|l| l.split([' ', ':']).nth(1) == Some(addr));
    // The memory table alone (Windows).
    let (found, log) = detect(&board(Memory::Ddr5, &[Maker::GSkill, Maker::Corsair]));
    assert!(found.devices.is_empty());
    assert!(!at(&log, "71") && !at(&log, "73"), "{log:?}");
    assert!(found.notes.iter().any(|n| n == MIXED_KIT), "{:?}", found.notes);
    // The kernel's files name G.Skill for HID 1 and Corsair for HID 3 (Linux).
    let b = Board {
        files: vec![ddr5_file(0x51, Maker::GSkill), ddr5_file(0x53, Maker::Corsair)],
        ..board(Memory::Ddr5, &[Maker::GSkill, Maker::Corsair])
    };
    let (found, log) = detect(&b);
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert!(at(&log, "71") && !at(&log, "73"), "{log:?}");
    // Every stick G.Skill's, but the kernel's files list HID 1 alone.
    let b = Board {
        files: vec![ddr5_file(0x51, Maker::GSkill)],
        ..board(Memory::Ddr5, &[Maker::GSkill])
    };
    let (found, log) = detect(&b);
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert!(at(&log, "71") && !at(&log, "73"), "{log:?}");
}

/// The same through the last search (`known`): it found ENE DDR5 sticks at HIDs 1
/// and 3; the next detection without a new search, with the memory table naming a
/// Corsair stick too, reads nothing at 0x71 or 0x73, and the note shows.
#[test]
fn an_ene_ddr5_stick_the_last_search_found_is_tested_again_only_where_a_search_now_may_look() {
    let mut rig = Rig::new();
    for (hub_at, stick_at) in [(0x51, 0x71), (0x53, 0x73)] {
        rig.mock.attach(hub_at, hub(0x00));
        rig.mock.attach(stick_at, ene("AUDA0-E6K5-0101", 8));
    }
    let on = settings(|s| s.ene_ddr5 = true);
    let found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::GSkill, Maker::GSkill]));
    assert_eq!(found.devices.len(), 2, "{:?}", found.notes);
    rig.take_log();
    let found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::GSkill, Maker::Corsair]));
    assert!(found.devices.is_empty());
    assert!(rig.take_log().is_empty());
    assert!(found.notes.iter().any(|n| n == MIXED_KIT), "{:?}", found.notes);
}

/// Decision 2 for the other families: a Kingston stick the last search found is read
/// again only where the kernel's files, where there are, list its slot; the HyperX
/// chip only where the memory table leaves SPD 0x54-0x57 empty.
#[test]
fn kingston_and_hyperx_chips_found_before_are_read_again_only_where_a_search_now_may_look() {
    let mut rig = Rig::new();
    rig.mock.attach(0x61, kingston(0x10));
    rig.mock.attach(0x63, kingston(0x10));
    let on = settings(|s| s.kingston = true);
    let files = |spds: &[u8]| Board {
        table: Vec::new(),
        files: spds.iter().map(|&a| ddr5_file(a, Maker::Kingston)).collect(),
        unread: Vec::new(),
    };
    let found = rig.detect(&on, &files(&[0x51, 0x53]));
    assert_eq!(found.devices.len(), 2, "{:?}", found.notes);
    rig.take_log();
    let found = rig.detect(&on, &files(&[0x51]));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    let log = rig.take_log();
    assert!(log.iter().any(|l| l.contains(" 61")) && log.iter().all(|l| !l.contains(" 63")), "{log:?}");
    // The HyperX chip.
    let mut rig = Rig::new();
    rig.mock.attach(0x50, ddr4_spd());
    rig.mock.attach(0x52, ddr4_spd());
    rig.mock.attach(p::HYPERX, hyperx());
    let found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::Kingston; 2]));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    rig.take_log();
    let found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::Kingston; 5]));
    assert!(found.devices.is_empty());
    assert!(rig.take_log().iter().all(|l| !l.contains(" 27")));
    assert!(found.notes.iter().any(|n| n.contains("a stick sits at SPD 0x54-0x57")), "{:?}", found.notes);
}

/// Third part of the boot memo's fix, decision 5: each part of a DDR5 search is kept
/// as begun before its first request on the bus, and with its result as it ends: what
/// the keeper is handed, with how many requests had gone out by then.
fn kept_as_it_went(b: &Board, on: &DramSettings, mock: &MockBus) -> Vec<(BootMemo, usize)> {
    let bus = SharedBus::spawn_memory(Box::new(mock.clone()), &addresses()).unwrap();
    let kept = std::cell::RefCell::new(Vec::new());
    let keep = |m: &BootMemo| kept.borrow_mut().push((m.clone(), mock.log().len()));
    let (left_alone, kit) = (sticks::LeftAlone::default(), kingston::Kit::new(Duration::ZERO, Duration::ZERO));
    let ask = detect::Ask {
        settings: on,
        board: b,
        epoch: Arc::default(),
        move_blocked: None,
        known: None,
        asked: false,
        ddr5: None,
        keep: &keep,
        left_alone: &left_alone,
        kit: &kit,
        gap: Duration::ZERO,
    };
    detect::search(&bus, &ask);
    kept.into_inner()
}

#[test]
fn each_part_of_a_ddr5_search_is_kept_as_begun_before_its_first_request() {
    // The slot search and ENE.
    let mock = MockBus::new("test memory SMBus");
    for (hub_at, stick_at) in [(0x51, 0x71), (0x53, 0x73)] {
        mock.attach(hub_at, hub(0x00));
        mock.attach(stick_at, ene("AUDA0-E6K5-0101", 8));
    }
    let kept = kept_as_it_went(
        &board(Memory::Ddr5, &[Maker::GSkill, Maker::GSkill]),
        &settings(|s| s.ene_ddr5 = true),
        &mock,
    );
    let ene_kept: Vec<BootMemo> = kept.iter().map(|(m, _)| m.clone()).collect();
    let log = mock.log();
    let first = |addrs: std::ops::RangeInclusive<u8>| log.iter().position(|op| addrs.contains(&op.addr())).unwrap();
    let states: Vec<_> = kept
        .iter()
        .map(|(m, at)| ((m.slots.clone(), m.slots_unfinished, m.ene_searched, m.ene.clone(), m.ene_unfinished), *at))
        .collect();
    assert_eq!(
        states,
        [
            ((Some(vec![]), true, false, vec![], false), 0),
            ((Some(vec![1, 3]), false, false, vec![], false), first(0x70..=0x77)),
            ((Some(vec![1, 3]), false, true, vec![], true), first(0x70..=0x77)),
            ((Some(vec![1, 3]), false, true, vec![1, 3], false), log.len()),
        ]
    );
    assert_eq!(first(0x50..=0x57), 0);
    // Kingston.
    let mock = MockBus::new("test memory SMBus");
    for (hub_at, stick_at) in [(0x51, 0x61), (0x53, 0x63)] {
        mock.attach(hub_at, hub(0x00));
        mock.attach(stick_at, kingston(0x10));
    }
    let kept = kept_as_it_went(
        &board(Memory::Ddr5, &[Maker::Kingston, Maker::Kingston]),
        &settings(|s| s.kingston = true),
        &mock,
    );
    let log = mock.log();
    let first_kingston = log.iter().position(|op| (0x60..=0x67).contains(&op.addr())).unwrap();
    let states: Vec<_> = kept
        .iter()
        .skip(2)
        .map(|(m, at)| ((m.kingston_searched, m.kingston.clone(), m.kingston_unfinished), *at))
        .collect();
    assert_eq!(states, [((true, vec![], true), first_kingston), ((true, vec![1, 3], false), log.len())]);
    // Through the service's run: the store is handed each of them, the slot search's
    // beginning first.
    static TEXTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    fn read() -> Option<String> {
        TEXTS.lock().unwrap().last().cloned()
    }
    fn write(text: &str) -> std::io::Result<()> {
        TEXTS.lock().unwrap().push(text.to_string());
        Ok(())
    }
    let mut rig = Rig::new();
    rig.run.boot.place = Some(MemoPlace::Store {
        read,
        write,
        older: None,
    });
    for (hub_at, stick_at) in [(0x51, 0x71), (0x53, 0x73)] {
        rig.mock.attach(hub_at, hub(0x00));
        rig.mock.attach(stick_at, ene("AUDA0-E6K5-0101", 8));
    }
    rig.detect(&settings(|s| s.ene_ddr5 = true), &board(Memory::Ddr5, &[Maker::GSkill, Maker::GSkill]));
    let texts: Vec<BootMemo> =
        TEXTS.lock().unwrap().iter().map(|t| serde_json::from_str(t).unwrap()).collect();
    assert_eq!(texts, ene_kept);
}

/// The notes for a part that began earlier in this boot and didn't finish.
const ENE_BEGAN: &str = "Memory stick lighting: the search for ENE DDR5 sticks began earlier and didn't finish. \
                         To search again, restart the PC.";
const KINGSTON_BEGAN: &str = "Memory stick lighting: the search for Kingston DDR5 sticks began earlier and didn't \
                              finish. To search again, restart the PC.";
const SLOTS_BEGAN: &str = "Memory stick lighting: the search for filled memory slots began earlier and didn't \
                           finish. To search again, restart the PC.";

/// Decision 5: a part kept as begun (the service ended in it: the emergency service
/// ended it, or it crashed) isn't run again in this boot, by a new start or a search
/// the user asks for: only what it found is tested again (nothing, if it found
/// nothing), and a note says so.
#[test]
fn a_part_of_a_ddr5_search_that_began_and_didnt_finish_isnt_run_again() {
    let gskill = board(Memory::Ddr5, &[Maker::GSkill, Maker::GSkill]);
    let detect = |memo: BootMemo, b: &Board, on: &DramSettings| {
        let mut rig = Rig::new();
        rig.run.boot.memo = Some(memo);
        rig.run.new_search_asked = true;
        for addr in [0x51, 0x53] {
            rig.mock.attach(addr, hub(0x00));
        }
        for addr in [0x61, 0x63] {
            rig.mock.attach(addr, kingston(0x10));
        }
        for addr in [0x71, 0x73] {
            rig.mock.attach(addr, ene("AUDA0-E6K5-0101", 8));
        }
        let found = rig.detect(on, b);
        (found, rig.take_log())
    };
    // The slot search.
    let on = settings(|s| s.ene_ddr5 = true);
    let slots = BootMemo {
        slots: Some(Vec::new()),
        slots_unfinished: true,
        ..BootMemo::default()
    };
    let (found, log) = detect(slots, &gskill, &on);
    assert!(log.is_empty(), "{log:?}");
    assert!(found.notes.iter().any(|n| n == SLOTS_BEGAN), "{:?}", found.notes);
    // ENE DDR5.
    let ene_begun = BootMemo {
        slots: Some(vec![1, 3]),
        ene_searched: true,
        ene_unfinished: true,
        ..BootMemo::default()
    };
    let (found, log) = detect(ene_begun, &gskill, &on);
    assert!(log.is_empty(), "{log:?}");
    assert!(found.notes.iter().any(|n| n == ENE_BEGAN), "{:?}", found.notes);
    assert!(found.notes.iter().all(|n| n != ALREADY_RAN));
    // Kingston: only what it found before it ended.
    let kingston_begun = BootMemo {
        slots: Some(vec![1, 3]),
        kingston_searched: true,
        kingston: vec![1],
        kingston_unfinished: true,
        ..BootMemo::default()
    };
    let (found, log) = detect(
        kingston_begun,
        &board(Memory::Ddr5, &[Maker::Kingston, Maker::Kingston]),
        &settings(|s| s.kingston = true),
    );
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert!(log.iter().all(|l| !l.contains(" 63") && !l.starts_with("R 5")), "{log:?}");
    assert!(found.notes.iter().any(|n| n == KINGSTON_BEGAN), "{:?}", found.notes);
}

/// Only a search the user asked for says that the Kingston DDR5 search already ran since
/// the PC last restarted (and what to do); a start of the service tests the sticks found
/// then and says nothing of it.
#[test]
fn only_a_search_the_user_asked_for_says_the_kingston_ddr5_search_already_ran() {
    const KINGSTON_RAN: &str = "Memory stick lighting: the search for Kingston DDR5 sticks already ran since the PC \
                                last restarted; Candela only tested the sticks it found then. To search again, \
                                restart the PC.";
    let detect = |asked: bool| {
        let mut rig = Rig::new();
        rig.run.boot.memo = Some(BootMemo {
            slots: Some(vec![1, 3]),
            kingston_searched: true,
            kingston: vec![1],
            ..BootMemo::default()
        });
        rig.run.new_search_asked = asked;
        for addr in [0x61, 0x63] {
            rig.mock.attach(addr, kingston(0x10));
        }
        let found = rig.detect(
            &settings(|s| s.kingston = true),
            &board(Memory::Ddr5, &[Maker::Kingston, Maker::Kingston]),
        );
        (found, rig.take_log())
    };
    let (found, log) = detect(true);
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert!(log.iter().all(|l| !l.contains(" 63")), "{log:?}");
    assert!(found.notes.iter().any(|n| n == KINGSTON_RAN), "{:?}", found.notes);
    let (found, log) = detect(false);
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert!(log.iter().all(|l| !l.contains(" 63")), "{log:?}");
    assert!(found.notes.iter().all(|n| !n.contains("already ran")), "{:?}", found.notes);
    // Fourth part, point 5: the family turned off and on again is a search the user
    // started; every stick lit, a rescan says nothing.
    let (on, off) = (settings(|s| s.kingston = true), settings(|_| {}));
    let kit_board = board(Memory::Ddr5, &[Maker::Kingston, Maker::Kingston]);
    let mut rig = Rig::new();
    rig.run.boot.memo = Some(BootMemo {
        slots: Some(vec![1, 3]),
        kingston_searched: true,
        kingston: vec![1],
        ..BootMemo::default()
    });
    rig.mock.attach(0x61, kingston(0x10));
    rig.mock.attach(0x63, kingston(0x10));
    assert!(rig.detect(&on, &kit_board).notes.iter().all(|n| n != KINGSTON_RAN));
    assert!(rig.detect(&off, &kit_board).notes.iter().all(|n| n != KINGSTON_RAN));
    let found = rig.detect(&on, &kit_board);
    assert!(found.notes.iter().any(|n| n == KINGSTON_RAN), "{:?}", found.notes);
    rig.run.boot.memo.as_mut().unwrap().kingston = vec![1, 3];
    rig.run.new_search_asked = true;
    let found = rig.detect(&on, &kit_board);
    assert_eq!(found.devices.len(), 2, "{:?}", found.notes);
    assert!(found.notes.iter().all(|n| n != KINGSTON_RAN), "{:?}", found.notes);
}

/// Fourth part of the boot memo's fix, point 5: the note that the ENE DDR5 search
/// already ran shows only for a search the user started (asked for, or the family
/// turned on since the service's last search; never a start of the service), and only
/// while the memory table names more G.Skill sticks than answered now.
#[test]
fn the_already_ran_note_shows_only_for_a_search_the_user_started_while_a_stick_is_missing() {
    let two = board(Memory::Ddr5, &[Maker::GSkill, Maker::GSkill]);
    let (on, off) = (settings(|s| s.ene_ddr5 = true), settings(|_| {}));
    // This boot's search found one of the two sticks.
    let memo = BootMemo {
        slots: Some(vec![1, 3]),
        ene_searched: true,
        ene: vec![1],
        ..BootMemo::default()
    };
    let rig = |memo: &BootMemo| {
        let mut rig = Rig::new();
        rig.run.boot.memo = Some(memo.clone());
        rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
        rig.mock.attach(0x73, ene("AUDA0-E6K5-0101", 8));
        rig
    };
    let ran = |found: &Detected| found.notes.iter().any(|n| n == ALREADY_RAN);
    // A start of the service: nothing said.
    let mut one = rig(&memo);
    let found = one.detect(&on, &two);
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert!(!ran(&found), "{:?}", found.notes);
    // A rescan: one stick more in the table than answered.
    one.run.new_search_asked = true;
    let found = one.detect(&on, &two);
    assert!(ran(&found), "{:?}", found.notes);
    // The family turned off and on again.
    assert!(!ran(&one.detect(&off, &two)));
    let found = one.detect(&on, &two);
    assert!(ran(&found), "{:?}", found.notes);
    // Every stick lit: a rescan says nothing.
    let mut both = rig(&BootMemo {
        ene: vec![1, 3],
        ..memo.clone()
    });
    assert!(!ran(&both.detect(&on, &two)));
    both.run.new_search_asked = true;
    let found = both.detect(&on, &two);
    assert_eq!(found.devices.len(), 2, "{:?}", found.notes);
    assert!(!ran(&found), "{:?}", found.notes);
}

/// Decision 5: the service's stop cuts the Kingston reads short (its time for them
/// ran out): what was found until then is kept, marked as not finished, and a later
/// start in this boot reads only there.
#[test]
fn a_kingston_search_the_stop_cut_short_is_kept_as_unfinished() {
    let mut rig = Rig::new();
    for (hub_at, stick_at) in [(0x51, 0x61), (0x53, 0x63)] {
        rig.mock.attach(hub_at, hub(0x00));
        rig.mock.attach(stick_at, kingston(0x10));
    }
    let kit = rig.run.kit.clone();
    rig.mock.set_hook(move |op| {
        if op.addr() == 0x63 {
            kit.ending.set(Instant::now() - kingston::LAST_TRY - Duration::from_millis(1));
        }
        None
    });
    let on = settings(|s| s.kingston = true);
    let kit_board = board(Memory::Ddr5, &[Maker::Kingston, Maker::Kingston]);
    let found = rig.detect(&on, &kit_board);
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    let memo = rig.run.boot.memo.clone().unwrap();
    assert_eq!((memo.kingston_searched, memo.kingston.clone(), memo.kingston_unfinished), (true, vec![1], true));
    // The next start of the service in this boot.
    let mut later = Rig::new();
    later.run.boot.memo = Some(memo);
    later.mock.attach(0x61, kingston(0x10));
    later.mock.attach(0x63, kingston(0x10));
    let found = later.detect(&on, &kit_board);
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert!(later.log().iter().all(|l| !l.contains(" 63")));
    assert!(found.notes.iter().any(|n| n == KINGSTON_BEGAN), "{:?}", found.notes);
}

/// Fourth part of the boot memo's fix, point 4: the service's stop began so long
/// before the Kingston part that none of its reads went out. The part hasn't run: it
/// isn't kept as begun or searched, and the next start in this boot reads.
#[test]
fn a_kingston_search_the_stop_kept_every_read_of_hasnt_run() {
    let mut rig = Rig::new();
    for (hub_at, stick_at) in [(0x51, 0x61), (0x53, 0x63)] {
        rig.mock.attach(hub_at, hub(0x00));
        rig.mock.attach(stick_at, kingston(0x10));
    }
    let kit = rig.run.kit.clone();
    // The stop begins during the slot search, its time for reads already over.
    rig.mock.set_hook(move |op| {
        if op.addr() == 0x53 {
            kit.ending.set(Instant::now() - kingston::LAST_TRY - Duration::from_millis(1));
        }
        None
    });
    let on = settings(|s| s.kingston = true);
    let kit_board = board(Memory::Ddr5, &[Maker::Kingston, Maker::Kingston]);
    let found = rig.detect(&on, &kit_board);
    assert!(found.devices.is_empty(), "{:?}", found.notes);
    assert!(rig.mock.log().iter().all(|op| !(0x60..=0x67).contains(&op.addr())));
    let memo = rig.run.boot.memo.clone().unwrap();
    assert_eq!((memo.slots.clone(), memo.slots_unfinished), (Some(vec![1, 3]), false));
    assert!(!memo.kingston_searched && !memo.kingston_unfinished, "{memo:?}");
    // The next start of the service in this boot.
    let mut later = Rig::new();
    later.run.boot.memo = Some(memo);
    later.mock.attach(0x61, kingston(0x10));
    later.mock.attach(0x63, kingston(0x10));
    let found = later.detect(&on, &kit_board);
    assert_eq!(found.devices.len(), 2, "{:?}", found.notes);
    assert!(found.notes.iter().all(|n| n != KINGSTON_BEGAN), "{:?}", found.notes);
    assert!(later.run.boot.memo.as_ref().unwrap().kingston_searched);
}

/// Fourth part of the boot memo's fix, point 4: an abandoned SMBus mutex. Met in the
/// slot search, it cuts that short (kept as unfinished with the slots found), and the
/// ENE part stops before its first request: it hasn't run, and the next start in this
/// boot searches there. Met in the ENE part's first request, it cuts that part short:
/// kept as unfinished, and the next search says so and doesn't run it again.
#[test]
fn a_ddr5_part_an_abandoned_mutex_halted_before_its_first_request_hasnt_run_and_one_after_is_unfinished() {
    let gskill = board(Memory::Ddr5, &[Maker::GSkill, Maker::GSkill]);
    let on = settings(|s| s.ene_ddr5 = true);
    let attached = || {
        let rig = Rig::new();
        for (hub_at, stick_at) in [(0x51, 0x71), (0x53, 0x73)] {
            rig.mock.attach(hub_at, hub(0x00));
            rig.mock.attach(stick_at, ene("AUDA0-E6K5-0101", 8));
        }
        rig
    };
    // The hold after the first request at `at` meets an abandoned mutex.
    let abandoned_after = |at: u8| {
        let mut rig = attached();
        let mock = rig.mock.clone();
        rig.mock.set_hook(move |op| {
            if op.addr() == at {
                mock.abandon_mutex();
            }
            None
        });
        let found = rig.detect(&on, &gskill);
        assert!(
            found.notes.iter().any(|n| n.contains("ended while holding the SMBus mutex")),
            "{:?}",
            found.notes
        );
        let log = rig.mock.log();
        (rig.run.boot.memo.clone().unwrap(), log)
    };
    let later = |memo: BootMemo| {
        let mut rig = attached();
        rig.run.boot.memo = Some(memo);
        let found = rig.detect(&on, &gskill);
        (found, rig.mock.log())
    };
    // Before the ENE part: the slot search's read at 0x53 meets it.
    let (memo, log) = abandoned_after(0x52);
    assert!(log.iter().all(|op| !(0x70..=0x77).contains(&op.addr())), "{log:?}");
    assert_eq!((memo.slots.clone(), memo.slots_unfinished), (Some(vec![1, 3]), true));
    assert!(!memo.ene_searched && !memo.ene_unfinished, "{memo:?}");
    let (found, log) = later(memo);
    assert_eq!(found.devices.len(), 2, "{:?}", found.notes);
    assert!(log.iter().all(|op| !(0x50..=0x57).contains(&op.addr())), "{log:?}");
    assert!(found.notes.iter().any(|n| n == SLOTS_BEGAN), "{:?}", found.notes);
    // After the ENE part's first request: its read at 0x71 meets it.
    let (memo, log) = abandoned_after(0x57);
    assert!(log.iter().any(|op| op.addr() == 0x71), "{log:?}");
    assert_eq!((memo.slots.clone(), memo.slots_unfinished), (Some(vec![1, 3]), false));
    assert!(memo.ene_searched && memo.ene_unfinished, "{memo:?}");
    let (found, log) = later(memo);
    assert!(found.notes.iter().any(|n| n == ENE_BEGAN), "{:?}", found.notes);
    assert!(log.iter().all(|op| op.addr() != 0x73), "{log:?}");
}

/// Fourth part of the boot memo's fix, point 4: another program kept the bus's lock
/// through the whole search, so none of its requests went out. No part is kept as run,
/// and the next start searches.
#[test]
fn a_ddr5_search_none_of_whose_requests_went_out_hasnt_run() {
    let gskill = board(Memory::Ddr5, &[Maker::GSkill, Maker::GSkill]);
    let on = settings(|s| s.ene_ddr5 = true);
    let mut rig = Rig::new();
    for (hub_at, stick_at) in [(0x51, 0x71), (0x53, 0x73)] {
        rig.mock.attach(hub_at, hub(0x00));
        rig.mock.attach(stick_at, ene("AUDA0-E6K5-0101", 8));
    }
    rig.mock.set_lock_miss(|_| true);
    let found = rig.detect(&on, &gskill);
    assert!(found.devices.is_empty());
    let memo = rig.run.boot.memo.clone().unwrap();
    assert_eq!(memo, BootMemo::default());
    let mut later = Rig::new();
    later.run.boot.memo = Some(memo);
    for (hub_at, stick_at) in [(0x51, 0x71), (0x53, 0x73)] {
        later.mock.attach(hub_at, hub(0x00));
        later.mock.attach(stick_at, ene("AUDA0-E6K5-0101", 8));
    }
    let found = later.detect(&on, &gskill);
    assert_eq!(found.devices.len(), 2, "{:?}", found.notes);
    assert!(found.notes.iter().all(|n| n != SLOTS_BEGAN && n != ENE_BEGAN), "{:?}", found.notes);
}

#[test]
fn a_hub_page_left_elsewhere_is_reported_and_left_alone() {
    let mut rig = Rig::new();
    rig.mock.attach(0x52, hub(0x04));
    rig.mock.attach(0x72, ene("AUDA0-E6K5-0101", 8));
    let on = settings(|s| s.ene_ddr5 = true);
    // G.Skill: KLEVV sticks are no longer looked for (section 14, question 37).
    let found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::GSkill]));
    assert!(
        found
            .notes
            .iter()
            .any(|n| n.contains("page register left at 4")),
        "{:?}",
        found.notes
    );
    assert_eq!(found.devices.len(), 1, "the slot still counts");
    assert_eq!(found.devices[0].info().name, "G.Skill Trident Z5 RGB / Z5 Neo RGB (0x72)");
    assert!(
        rig.mock
            .log()
            .iter()
            .all(|op| op.addr() != 0x52 || !op.is_write())
    );
}

#[test]
fn a_mixed_ddr5_kit_is_left_alone() {
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
    let on = settings(|s| s.ene_ddr5 = true);
    let found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::GSkill, Maker::Kingston]));
    assert!(found.devices.is_empty());
    assert!(rig.mock.log().iter().all(|op| op.addr() != 0x71));
    assert!(
        found.notes.iter().any(|n| n.contains("mixed kit")),
        "{:?}",
        found.notes
    );
    // Unless the kernel's file names an ENE maker for that very hub.
    let mut rig = Rig::new();
    rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
    let files = vec![
        Stick {
            memory: Some(Memory::Ddr5),
            by_id: Some(Maker::GSkill),
            spd: Some(0x51),
            ..Stick::default()
        },
        Stick {
            memory: Some(Memory::Ddr5),
            by_id: Some(Maker::Kingston),
            spd: Some(0x53),
            ..Stick::default()
        },
    ];
    let b = Board {
        table: board(Memory::Ddr5, &[Maker::GSkill, Maker::Kingston]).table,
        files,
        unread: Vec::new(),
    };
    let found = rig.detect(&on, &b);
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert!(
        rig.mock.log().iter().all(|op| op.addr() != 0x73),
        "not the Kingston stick's"
    );
    assert!(
        rig.mock.log().iter().all(|op| !p::SPD.contains(&op.addr())),
        "the files gave the slots"
    );
}

#[test]
fn ddr5_identity_wants_the_ddr5_version_and_a_plausible_led_count() {
    for (version, leds, found) in [
        ("AUDA0-E6K5-0101", 8, true),
        ("AUDA0-E6K5-0101", 10, true),
        ("AUDA0-E6K5-0101", 11, false),
        ("AUDA0-E6K5-0101", 0, false),
        ("DIMM_LED-0102", 5, false),
        ("AUDA0-E6K5-0102", 8, false),
    ] {
        let mut rig = Rig::new();
        rig.mock.attach(0x50, hub(0x00));
        rig.mock.attach(0x70, ene(version, leds));
        let on = settings(|s| s.ene_ddr5 = true);
        let result = rig.detect(&on, &board(Memory::Ddr5, &[Maker::GSkill]));
        assert_eq!(
            result.devices.len(),
            usize::from(found),
            "{version} {leds}: {:?}",
            result.notes
        );
        // Identity on DDR5 is pointer reads only: no data write (7.1.4).
        assert!(
            rig.mock
                .log()
                .iter()
                .all(|op| !op.is_write() || p::pointed(op).is_some())
        );
    }
}

/// The requests that went to `addr`, in order.
fn at(log: &[Op], addr: u8) -> Vec<String> {
    log.iter().filter(|op| op.addr() == addr).map(wire).collect()
}

/// Section 14, question 31: on DDR5 the identity runs in the order of 6.3, as
/// OpenRGB runs it there too. The two reads come first, and nothing at all is
/// written where they fail; a "Micron" chip gets no version pointer.
#[test]
fn ddr5_reads_the_signature_and_the_micron_check_before_any_other_request() {
    let on = settings(|s| s.ene_ddr5 = true);
    let gskill = board(Memory::Ddr5, &[Maker::GSkill]);
    // A stick: presence, 0xA0-0xAF, then the pointer reads of "Micron", the
    // version and the LED count (G5), before anything else at its address.
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
    let found = rig.detect(&on, &gskill);
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert_eq!(at(&rig.mock.log(), 0x71), g5(0x71));
    // A chip that answers, but not with the ENE signature: reads only.
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    rig.mock.attach(0x71, |op: &Op| match op {
        Op::ReadByte { .. } | Op::ReadByteData { .. } => Ok(Reply::Byte(0x55)),
        _ => Ok(Reply::Done),
    });
    let found = rig.detect(&on, &gskill);
    let log = rig.mock.log();
    assert!(found.devices.is_empty());
    assert!(log.iter().all(|op| !op.is_write()), "{:?}", rig.log());
    assert_eq!(at(&log, 0x71), lines(&["RB 71", "R 71: A0"]));
    assert!(found.notes.iter().any(|n| n.contains("ENE signature")), "{:?}", found.notes);
    // Nothing answers: nothing written either.
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    assert!(rig.detect(&on, &gskill).devices.is_empty());
    assert!(rig.mock.log().iter().all(|op| !op.is_write()));
    assert_eq!(at(&rig.mock.log(), 0x71), lines(&["RB 71", "R 71: 00"]));
    // "Micron": the 16 pointer reads of that check, and nothing after them.
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    let chip = ene("AUDA0-E6K5-0101", 8);
    chip.state().regs[0x1030..0x1036].copy_from_slice(b"Micron");
    rig.mock.attach(0x71, chip);
    let found = rig.detect(&on, &gskill);
    assert!(found.devices.is_empty());
    assert_eq!(at(&rig.mock.log(), 0x71), g5(0x71)[..17 + 32]);
    assert!(found.notes.iter().any(|n| n.contains("Micron")), "{:?}", found.notes);
    // The gate holds it too: no pointer at a DDR5 stick's address before the gate
    // saw its signature answered.
    let s = Session::new(Rules { board: Some(Memory::Ddr5), ..Rules::default() }, Arc::default(), 0);
    s.allow_ene_ddr5(1);
    for reg in [p::VERSION, p::MICRON, p::LED_COUNT] {
        assert!(refused(&s, Scope::Detect, &p::read_register(0x71, reg)), "0x{reg:04X}");
    }
    assert!(!refused(&s, Scope::Detect, &[Op::ReadByte { addr: 0x71 }]));
    assert!(!refused(&s, Scope::Detect, &[Op::ReadByteData { addr: 0x71, cmd: 0xA0 }]));
    s.sign(0x71);
    assert!(!refused(&s, Scope::Detect, &p::read_register(0x71, p::VERSION)));
}

/// Section 14, question 35: the gate takes "the signature passed here" from the
/// answers it sees, not from the search. A wrong answer, a hold that failed or
/// met an abandoned mutex, or a new epoch, and the pointer stays shut; without
/// the answers an identity doesn't count either.
#[test]
fn the_gate_takes_the_signatures_from_the_answers_it_sees() {
    let mock = MockBus::new("memory");
    let bus = SharedBus::spawn_memory(Box::new(mock.clone()), &addresses()).unwrap();
    let rules = Rules { board: Some(Memory::Ddr4), ene_ddr4: true, ..Rules::default() };
    let epoch: Arc<AtomicU64> = Arc::default();
    let s = Session::new(rules, Arc::clone(&epoch), 0);
    let port = Port::new(&bus, Arc::clone(&s), Scope::Detect, &[0x71, 0x72]);
    let chip = ene("DIMM_LED-0102", 5);
    mock.attach(0x71, chip.clone());
    let version = |addr| p::read_register(addr, p::VERSION);
    let read_signature = |addr| {
        let _ = port.one(Op::ReadByte { addr });
        for cmd in p::ENE_SIGNATURE {
            let _ = port.one(Op::ReadByteData { addr, cmd });
        }
    };
    let generation = Chip::EneDdr4 { generation: Generation::First, leds: 5 };
    // Before any answer: shut, and an identity the search claims doesn't count.
    assert!(refused(&s, Scope::Detect, &version(0x71)));
    s.verify(0x71, generation);
    assert!(!s.verified(0x71));
    // Every answer right: open.
    read_signature(0x71);
    assert!(!refused(&s, Scope::Detect, &version(0x71)));
    s.verify(0x71, generation);
    assert!(s.verified(0x71));
    // One wrong answer spoils it.
    mock.attach(0x71, |op: &Op| match op {
        Op::ReadByteData { cmd: 0xA7, .. } => Ok(Reply::Byte(0x00)),
        Op::ReadByte { .. } => Ok(Reply::Byte(0)),
        Op::ReadByteData { cmd, .. } => Ok(Reply::Byte(cmd.wrapping_sub(0xA0))),
        _ => Ok(Reply::Done),
    });
    read_signature(0x71);
    assert!(refused(&s, Scope::Detect, &version(0x71)));
    // A read that failed spoils it too.
    mock.attach(0x71, chip.clone());
    read_signature(0x71);
    assert!(!refused(&s, Scope::Detect, &version(0x71)));
    mock.attach(0x71, |_: &Op| Err(DeviceError::Io("gone".into())));
    let _ = port.one(Op::ReadByteData { addr: 0x71, cmd: 0xA3 });
    assert!(refused(&s, Scope::Detect, &version(0x71)));
    // A new epoch (a wake-up) spends what was seen.
    mock.attach(0x71, chip);
    read_signature(0x71);
    assert!(!refused(&s, Scope::Detect, &version(0x71)));
    epoch.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    assert!(refused(&s, Scope::Detect, &version(0x71)));
    // A hold that took an abandoned mutex teaches the gate nothing.
    mock.attach(0x72, ene("DIMM_LED-0102", 5));
    mock.abandon_mutex();
    let _ = port.one(Op::ReadByte { addr: 0x72 });
    for cmd in p::ENE_SIGNATURE {
        let _ = port.one(Op::ReadByteData { addr: 0x72, cmd });
    }
    assert!(s.saw_abandoned());
    assert!(!s.verified(0x72));
    // Corsair: the information block only after its two signature registers
    // answered at that address.
    let rules = Rules { board: Some(Memory::Ddr4), corsair: true, ..Rules::default() };
    let s = Session::new(rules, Arc::default(), bus.abandoned_count());
    s.allow_corsair(1);
    let info = crate::corsair_dram::info_ops(0x59);
    assert!(refused(&s, Scope::Detect, &info));
    s.verify(0x59, Chip::CorsairDdr4 { line: &p::CORSAIR_LINES[0] });
    assert!(!s.verified(0x59));
    let port = Port::new(&bus, Arc::clone(&s), Scope::Detect, &[0x59]);
    mock.attach(0x59, |op: &Op| match op {
        Op::ReadByteData { cmd: 0x43, .. } => Ok(Reply::Byte(0x1A)),
        Op::ReadByteData { cmd: 0x44, .. } => Ok(Reply::Byte(0x04)),
        _ => Err(DeviceError::Io("no".into())),
    });
    assert!(detect::corsair_signature(&port, 0x59).unwrap());
    assert!(!refused(&s, Scope::Detect, &info));
}

/// Section 14, question 37: KLEVV DDR5 sticks are named from the memory table
/// and get nothing at all, whatever is switched on.
#[test]
fn a_klevv_ddr5_stick_is_named_and_gets_nothing() {
    let all = settings(|s| {
        s.ene_ddr5 = true;
        s.ene_ddr4 = true;
        s.ene_ddr4_move = true;
        s.xtreem = true;
        s.kingston = true;
        s.corsair_ddr4 = true;
    });
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
    let found = rig.detect(&all, &board(Memory::Ddr5, &[Maker::Klevv]));
    assert!(found.devices.is_empty());
    assert!(rig.mock.log().is_empty(), "{:?}", rig.log());
    assert!(found.notes.iter().any(|n| n.contains("KLEVV DDR5 RGB") && n.contains("sends them nothing")), "{:?}", found.notes);
    // Beside a G.Skill stick, on Linux where the kernel's files tell the slots:
    // only the G.Skill stick's address.
    let mut rig = Rig::new();
    let gskill = ene("AUDA0-E6K5-0101", 8);
    rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
    rig.mock.attach(0x73, gskill);
    let file = |maker, spd| Stick { memory: Some(Memory::Ddr5), by_id: None, by_text: None, spd: Some(spd), ..table_stick(Memory::Ddr5, maker) };
    let b = Board {
        table: board(Memory::Ddr5, &[Maker::Klevv, Maker::GSkill]).table,
        files: vec![
            Stick { by_text: Some(Maker::Klevv), ..file(Maker::Klevv, 0x51) },
            Stick { by_id: Some(Maker::GSkill), ..file(Maker::GSkill, 0x53) },
        ],
        unread: Vec::new(),
    };
    let found = rig.detect(&all, &b);
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert_eq!(found.devices[0].info().id, "dram_lighting:piix4-0:73");
    assert!(rig.mock.log().iter().all(|op| op.addr() != 0x71), "{:?}", rig.log());
    // Without the files the slots aren't known: a mixed kit, left alone.
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    rig.mock.attach(0x53, hub(0x00));
    rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
    rig.mock.attach(0x73, ene("AUDA0-E6K5-0101", 8));
    let found = rig.detect(&all, &board(Memory::Ddr5, &[Maker::Klevv, Maker::GSkill]));
    assert!(found.devices.is_empty());
    assert!(rig.mock.log().iter().all(|op| !(0x70..=0x77).contains(&op.addr())), "{:?}", rig.log());
    // Nor does the notice of what needs PawnIO name it.
    let table = smbios(&[(0x22, "KLEVV", "KD5AGUA80-64A600G", [0x00, 0x00])]);
    assert!(driven_sticks(&table, &all).is_empty());
}

/// Section 14, question 36: no Kingston reads on a DDR4 board whose memory table
/// names Corsair too: 0x58 plus the slot is where Corsair's chip sits.
#[test]
fn kingston_is_not_read_on_a_ddr4_board_that_names_corsair() {
    let on = settings(|s| {
        s.kingston = true;
        s.corsair_ddr4 = true;
    });
    let mut rig = Rig::new();
    rig.mock.attach(0x50, ddr4_spd());
    rig.mock.attach(0x51, ddr4_spd());
    rig.mock.attach(0x58, kingston(0x23));
    let found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::Kingston, Maker::Corsair]));
    assert!(rig.mock.log().iter().all(|op| !(0x58..=0x5F).contains(&op.addr())), "{:?}", rig.log());
    assert!(found.notes.iter().any(|n| n.contains("Kingston sticks aren't looked for")), "{:?}", found.notes);
    // The gate holds it: no Kingston rule, no Kingston read, even at a slot.
    let s = Session::new(Rules { board: Some(Memory::Ddr4), ..Rules::default() }, Arc::default(), 0);
    s.allow_kingston(0);
    assert!(refused(&s, Scope::Detect, &[p::read_word(0x58, 0x01)]));
    // A board of Kingston sticks alone is read as before (and since wave 2 lit).
    let mut rig = Rig::new();
    rig.mock.attach(0x50, ddr4_spd());
    rig.mock.attach(0x58, kingston(0x23));
    let found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::Kingston]));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
}

#[test]
fn ene_ddr4_identity_matches_every_reply() {
    // A wrong signature byte, an unknown version, too many LEDs, none.
    // Version, LED count, a signature command and the wrong answer it gives,
    // whether the stick is found.
    type Case = (&'static str, u8, Option<(u8, u8)>, bool);
    let cases: [Case; 6] = [
        ("DIMM_LED-0102", 5, None, true),
        ("DIMM_LED-0102", 6, None, false),
        ("DIMM_LED-0102", 0, None, false),
        ("AUMA0-E6K5-1113", 5, None, false),
        ("DIMM_LED-0103", 5, Some((0xA7, 0x08)), false),
        ("AUDA0-E6K5-0101", 10, None, true),
    ];
    for (version, leds, bad, ok) in cases {
        let mut rig = Rig::new();
        let chip = ene(version, leds);
        let mut sim = chip.clone();
        rig.mock.attach(0x3A, move |op: &Op| match (op, bad) {
            (Op::ReadByteData { cmd, .. }, Some((c, v))) if *cmd == c => Ok(Reply::Byte(v)),
            _ => sim.handle(op),
        });
        let on = settings(|s| s.ene_ddr4 = true);
        let found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::GSkill]));
        assert_eq!(
            found.devices.len(),
            usize::from(ok),
            "{version} {leds} {bad:?}: {:?}",
            found.notes
        );
    }
    // The presence fallback: no receive byte, a read of command 0x00.
    let mut rig = Rig::new();
    let chip = ene("DIMM_LED-0102", 5);
    chip.state().answers_receive_byte = false;
    rig.mock.attach(0x3B, chip);
    let found = rig.detect(
        &settings(|s| s.ene_ddr4 = true),
        &board(Memory::Ddr4, &[Maker::GSkill]),
    );
    assert_eq!(found.devices.len(), 1);
    assert_in_order(&rig.log(), &lines(&["RB 3B", "R 3B: 00", "R 3B: A0"]));
}

/// Before wave 2 every model, supported or not, gave a "recognised" note; now a
/// supported one is a device and the others are named and get nothing (G19).
#[test]
fn kingston_replies_are_matched_word_by_word() {
    for (model, ddr5, expect, lit) in [
        (0x23, false, "Kingston FURY Beast RGB DDR4 (0x5A)", true),
        (0x21, false, "Kingston FURY Beast RGB White DDR4 (0x5A)", true),
        (0x10, true, "Kingston FURY Beast RGB DDR5 (0x62)", true),
        (0x15, true, "(later revision) (0x62)", true),
        (0x14, true, "Renegade RGB Limited Edition", false),
        (0x20, true, "second version of its interface", false),
        (0x13, true, "unknown model byte 0x13", false),
        (0x11, false, "unknown model byte 0x11", false),
    ] {
        let mut rig = Rig::new();
        let (memory, spd, chip) = if ddr5 {
            (Memory::Ddr5, 0x52, 0x62)
        } else {
            (Memory::Ddr4, 0x52, 0x5A)
        };
        if ddr5 {
            rig.mock.attach(spd, hub(0));
        } else {
            rig.mock.attach(spd, ddr4_spd());
        }
        rig.mock.attach(chip, kingston(model));
        let found = rig.detect(
            &settings(|s| s.kingston = true),
            &board(memory, &[Maker::Kingston]),
        );
        if lit {
            assert_eq!(found.devices.len(), 1, "{model:02X}: {:?}", found.notes);
            assert!(found.devices[0].info().name.ends_with(expect), "{}", found.devices[0].info().name);
        } else {
            assert!(found.devices.is_empty(), "{model:02X}");
            assert!(
                found.notes.iter().any(|n| n.contains(expect) && n.contains("Candela sends it nothing")),
                "{model:02X}: {:?}",
                found.notes
            );
        }
        assert!(rig.mock.log().iter().all(|op| !op.is_write()));
    }
    // 0xFFFF is a failed read (tried three times, G19), and a wrong letter is not
    // FURY: nothing lit, nothing written. Only the failed read is noted (it may
    // be a stick that answers only after the begin write, question 48).
    for (word, tries, noted) in [(0xFFFF, 3, true), (0x4600, 1, false)] {
        let mut rig = Rig::new();
        rig.mock.attach(0x50, ddr4_spd());
        let mut chip = kingston(0x23);
        rig.mock.attach(0x58, move |op: &Op| match op {
            Op::ReadWordData { cmd: 2, .. } => Ok(Reply::Word(word)),
            other => chip.handle(other),
        });
        let found = rig.detect(
            &settings(|s| s.kingston = true),
            &board(Memory::Ddr4, &[Maker::Kingston]),
        );
        assert!(found.devices.is_empty());
        let reads = rig.log().iter().filter(|l| *l == "RW 58: 02").count();
        assert_eq!(reads, tries, "{word:04X}");
        assert!(rig.log().iter().all(|l| l != "RW 58: 03"), "nothing after the word that failed");
        assert_eq!(
            found.notes.iter().any(|n| n.contains("couldn't be read without a write at 0x58")),
            noted,
            "{:?}",
            found.notes
        );
        assert!(rig.mock.log().iter().all(|op| !op.is_write()));
    }
}

/// Before wave 2 the kernel's pair stood in for the reads; now the five reads
/// always run (question 42), and the pair only names the stick more closely.
#[test]
fn the_kernels_kingston_pair_names_a_ddr5_stick_whose_reads_passed() {
    let file = |pair| Stick {
        memory: Some(Memory::Ddr5),
        by_id: Some(Maker::Kingston),
        spd: Some(0x51),
        kingston_pair: Some(pair),
        module_type: Some(0x02),
        ..Stick::default()
    };
    let on = settings(|s| s.kingston = true);
    for (pair, model, name) in [
        ((1, 0x13), 0x10, "Kingston FURY Beast RGB DDR5 (0x61)"),
        ((2, 0x12), 0x12, "Kingston FURY Renegade RGB White DDR5 (0x61)"),
        // The pair doesn't fit the model the chip gives: the model names it.
        ((1, 0x13), 0x11, "Kingston FURY Renegade RGB DDR5 (0x61)"),
    ] {
        let mut rig = Rig::new();
        rig.mock.attach(0x61, kingston(model));
        let b = Board { table: Vec::new(), files: vec![file(pair)], unread: Vec::new() };
        let found = rig.detect(&on, &b);
        assert_in_order(&rig.log(), &lines(&["RW 61: 01", "RW 61: 06"]));
        assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
        assert_eq!(found.devices[0].info().name, name);
    }
    // Words that can't be read: named by the pair, and dark.
    let mut rig = Rig::new();
    let b = Board { table: Vec::new(), files: vec![file((1, 0x13))], unread: Vec::new() };
    let found = rig.detect(&on, &b);
    assert!(found.devices.is_empty());
    assert_eq!(rig.log(), lines(&["RW 61: 01", "RW 61: 01", "RW 61: 01"]));
    assert!(
        found.notes.iter().any(|n| n.contains("Kingston FURY Beast RGB DDR5 at 0x61 (named by its SPD file)")),
        "{:?}",
        found.notes
    );
}

/// Before wave 2 four Kingston sticks and the HyperX chip were all only
/// recognised; now the four are lit, the search still writes nothing, and a kit
/// whose Kingston chips answered never reaches 0x27 (2.5.2: a kit doesn't carry
/// both chips).
#[test]
fn the_search_writes_nothing_and_a_kit_of_kingston_chips_never_reaches_0x27() {
    let mut rig = Rig::new();
    for n in 0..4 {
        rig.mock.attach(0x50 + n, ddr4_spd());
        rig.mock.attach(0x58 + n, kingston(0x23));
    }
    rig.mock.attach(p::HYPERX, hyperx());
    let b = board(Memory::Ddr4, &[Maker::Kingston; 4]);
    let all = settings(|s| {
        s.ene_ddr4 = true;
        s.xtreem = true;
        s.kingston = true;
    });
    let found = rig.detect(&all, &b);
    assert_eq!(found.devices.len(), 4, "{:?}", found.notes);
    assert!(rig.mock.log().iter().all(|op| !op.is_write()), "{:?}", rig.log());
    assert!(rig.mock.log().iter().all(|op| op.addr() != p::HYPERX), "{:?}", rig.log());
    // The same switches again: only the four are tested again, by reads.
    rig.mock.take_log();
    let found = rig.detect(&all, &b);
    assert_eq!(found.devices.len(), 4);
    let log = rig.mock.log();
    assert!(log.iter().all(|op| (0x58..=0x5B).contains(&op.addr()) && !op.is_write()), "{:?}", rig.log());
}

/// Section 14, question 44, and G19: 0x27 only on a DDR4 board where every
/// filled slot names Kingston alone, no stick sits at SPD 0x54-0x57 and no
/// Kingston chip answered. Before wave 2 this test asked for "HyperX" in the
/// memory table; that rule is gone.
#[test]
fn hyperx_is_looked_for_only_on_a_ddr4_board_of_kingston_sticks_alone() {
    let on = settings(|s| s.kingston = true);
    let probed = |rig: &Rig| rig.mock.log().iter().any(|op| op.addr() == p::HYPERX);
    // The FURY kit with the HyperX chip: looked for, whatever the part number.
    let mut rig = Rig::new();
    rig.mock.attach(p::HYPERX, hyperx());
    rig.mock.attach(0x50, ddr4_spd());
    let found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::Kingston]));
    assert!(probed(&rig));
    assert_eq!(found.devices.len(), 1);
    // A filled slot of another maker, a DDR5 board, a Kingston chip that answered.
    for (b, kingston_chip) in [
        (board(Memory::Ddr4, &[Maker::Kingston, Maker::GSkill]), false),
        (board(Memory::Ddr5, &[Maker::Kingston]), false),
        (board(Memory::Ddr4, &[Maker::Kingston]), true),
    ] {
        let mut rig = Rig::new();
        rig.mock.attach(p::HYPERX, hyperx());
        rig.mock.attach(0x50, ddr4_spd());
        rig.mock.attach(0x51, hub(0));
        if kingston_chip {
            rig.mock.attach(0x58, kingston(0x23));
        }
        let all = settings(|s| {
            s.kingston = true;
            s.ene_ddr4 = true;
            s.ene_ddr5 = true;
        });
        rig.detect(&all, &b);
        assert!(!probed(&rig), "{b:?}: {:?}", rig.log());
    }
    // A stick at SPD 0x54-0x57: the chip drives four slots only.
    let mut rig = Rig::new();
    rig.mock.attach(p::HYPERX, hyperx());
    rig.mock.attach(0x50, ddr4_spd());
    rig.mock.attach(0x54, ddr4_spd());
    let found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::Kingston; 2]));
    assert!(!probed(&rig), "{:?}", rig.log());
    assert!(found.notes.iter().any(|n| n.contains("SPD 0x54-0x57")), "{:?}", found.notes);
    // More than four sticks in the memory table: the same.
    let mut rig = Rig::new();
    rig.mock.attach(p::HYPERX, hyperx());
    rig.mock.attach(0x50, ddr4_spd());
    let found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::Kingston; 5]));
    assert!(!probed(&rig), "{:?}", rig.log());
    assert!(found.notes.iter().any(|n| n.contains("four slots only")), "{:?}", found.notes);
}

#[test]
fn nothing_starts_while_another_lighting_program_runs() {
    let mut rig = Rig::new();
    rig.mock.attach(0x71, ene("DIMM_LED-0102", 5));
    let on = settings(|s| s.ene_ddr4 = true);
    let b = board(Memory::Ddr4, &[Maker::GSkill]);
    let busy: Running = Arc::new(|| vec!["explorer.exe".to_string(), "OpenRGB.exe".to_string()]);
    let found = rig.detect_at(&on, &b, busy, Instant::now());
    assert!(found.devices.is_empty());
    assert!(rig.mock.log().is_empty());
    assert!(found.notes[0].contains("OpenRGB"), "{:?}", found.notes);
    // G.Skill's helper, as the process list names it when it is in G.Skill's folder
    // (conflicts::with_folder).
    let gskill: Running = Arc::new(|| vec![r"\g.skill\trident z lighting control\hid".to_string()]);
    let found = rig.detect_at(&on, &b, gskill, Instant::now());
    assert!(found.devices.is_empty());
    assert!(rig.mock.log().is_empty());
    assert!(
        found.notes[0].contains("doesn't start while G.Skill Trident Z Lighting Control runs"),
        "{:?}",
        found.notes
    );
    // A stick doesn't start while one runs either.
    let running = Arc::new(Mutex::new(Vec::<String>::new()));
    let list = Arc::clone(&running);
    let lister: Running = Arc::new(move || list.lock().unwrap().clone());
    let mut found = rig.detect_at(&on, &b, lister, Instant::now());
    rig.mock.take_log();
    // Kingston's service, as docs/research/makers-programs-process-names.md names it
    // (section 13). Until 2026-12-24 this was G.Skill's guessed "Trident Z Lighting
    // Control.exe", which nothing runs as.
    running
        .lock()
        .unwrap()
        .push("FuryControllerService.exe".into());
    let err = found.devices[0].start().unwrap_err();
    assert!(
        err.to_string().contains("Kingston FURY CTRL"),
        "{err}"
    );
    assert!(rig.mock.log().is_empty());
}

/// A program that drives memory lighting starts while the stick is lit: the stick
/// is handed back once, also while the lighting stands still, and nothing more is
/// sent until the program is gone.
#[test]
fn a_lit_stick_is_left_to_a_program_that_starts_later() {
    let mut rig = Rig::new();
    let chip = ene("DIMM_LED-0102", 5);
    rig.mock.attach(0x71, chip.clone());
    let running = Arc::new(Mutex::new(vec!["gcc.exe".to_string()]));
    let list = Arc::clone(&running);
    let lister: Running = Arc::new(move || list.lock().unwrap().clone());
    let on = settings(|s| s.ene_ddr4 = true);
    let mut found = rig.detect_at(&on, &board(Memory::Ddr4, &[Maker::GSkill]), lister, Instant::now());
    let dev = &mut found.devices[0];
    assert_eq!(dev.capabilities().keepalive_ms, Some(6000), "a look every 3 s without a new frame");
    dev.start().unwrap();
    dev.write_frame(&[rgb(9, 8, 7); 5]).unwrap();
    rig.mock.take_log();
    // Standing still, nothing is sent.
    dev.keepalive().unwrap();
    dev.write_frame(&[rgb(9, 8, 7); 5]).unwrap();
    assert!(rig.mock.log().is_empty());

    running.lock().unwrap().push("GCC.exe".into());
    let e = dev.keepalive().unwrap_err().to_string();
    assert!(e.contains("Gigabyte Control Center"), "{e}");
    assert_eq!(chip.state().regs[0x8020], 0, "its own effect again");
    assert!(!rig.mock.take_log().is_empty());
    // Nothing more goes out, whatever is asked.
    assert!(dev.write_frame(&[rgb(1, 2, 3); 5]).is_err());
    assert!(dev.keepalive().is_err());
    dev.stop().unwrap();
    assert!(dev.start().is_err());
    assert!(rig.mock.log().is_empty());

    // Gone: the service's next start takes it again.
    running.lock().unwrap().pop();
    dev.start().unwrap();
    dev.write_frame(&[rgb(0x10, 0x20, 0x30); 5]).unwrap();
    assert_eq!(chip.state().regs[0x8020], 1);
    assert_eq!(&chip.state().regs[0x8000..0x8003], &[0x10, 0x30, 0x20]);
}

#[test]
fn ddr4_frames_fall_back_to_one_byte_per_pointer_write_without_block_writes() {
    let mut rig = Rig::new();
    let chip = ene("DIMM_LED-0102", 5);
    chip.state().block_writes = false;
    rig.mock.attach(0x71, chip.clone());
    let mut found = rig.detect(
        &settings(|s| s.ene_ddr4 = true),
        &board(Memory::Ddr4, &[Maker::GSkill]),
    );
    let dev = &mut found.devices[0];
    dev.start().unwrap();
    dev.write_frame(&[rgb(0x10, 0x20, 0x30); 5]).unwrap();
    assert_eq!(&chip.state().regs[0x8000..0x8003], &[0x10, 0x30, 0x20]);
    assert_eq!(&chip.state().regs[0x800C..0x800F], &[0x10, 0x30, 0x20]);
    rig.mock.take_log();
    dev.write_frame(&[rgb(1, 2, 3); 5]).unwrap();
    let log = rig.log();
    assert_eq!(log.len(), 30, "a pointer and a byte per colour byte");
    assert_eq!(log[..2], lines(&["W 71: 00 80 00", "W 71: 01 01"]));
}

#[test]
fn a_stick_that_was_never_started_is_not_handed_back() {
    let mut rig = Rig::new();
    rig.mock.attach(0x71, ene("DIMM_LED-0102", 5));
    let mut found = rig.detect(
        &settings(|s| s.ene_ddr4 = true),
        &board(Memory::Ddr4, &[Maker::GSkill]),
    );
    rig.mock.take_log();
    found.devices[0].stop().unwrap();
    assert!(rig.mock.log().is_empty());
    assert!(found.devices[0].write_frame(&[rgb(0, 0, 0); 5]).is_err());
    assert!(found.devices[0].write_frame(&[rgb(0, 0, 0); 4]).is_err());
}

#[test]
fn a_ddr5_stick_hands_back_what_it_showed_before_candela_first_took_it() {
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0));
    let chip = ene("AUDA0-E6K5-0101", 8);
    chip.state().regs[0x8021] = 5;
    rig.mock.attach(0x71, chip.clone());
    let on = settings(|s| s.ene_ddr5 = true);
    let b = board(Memory::Ddr5, &[Maker::GSkill]);
    let mut found = rig.detect(&on, &b);
    found.devices[0].start().unwrap();
    // The device is opened again (a new search) before it was handed back: it
    // still restores the rainbow, not Candela's static effect.
    drop(found);
    let mut found = rig.detect(&on, &b);
    found.devices[0].start().unwrap();
    found.devices[0].write_frame(&[rgb(1, 2, 3); 8]).unwrap();
    found.devices[0].stop().unwrap();
    assert_eq!(chip.reg(0x8021), 5);
}

// ---------------------------------------------------------------------------
// Limits (section 8), layout (section 9) and the switches.

fn found(addr: u8, chip: Chip) -> FoundStick {
    FoundStick {
        addr,
        chip,
        version: String::new(),
        maker: None,
        named: None,
    }
}

#[test]
fn the_frame_rate_stays_at_10_or_below_for_the_whole_bus() {
    let ddr4 = found(
        0x70,
        Chip::EneDdr4 {
            generation: Generation::First,
            leds: 5,
        },
    );
    let ddr5 = |a| found(a, Chip::EneDdr5 { leds: 8 });
    assert_eq!(frame_rate(std::slice::from_ref(&ddr4)), 10.0);
    assert_eq!(frame_rate(&[]), 10.0);
    let four = [ddr5(0x70), ddr5(0x71), ddr5(0x72), ddr5(0x73)];
    let two = &four[..2];
    assert!(
        frame_rate(&four) < frame_rate(two),
        "more sticks, fewer frames"
    );
    assert!(frame_rate(&four) >= 1.0);
    assert!(
        frame_rate(two) < 10.0,
        "DDR5's byte-wise frames are slow (8)"
    );
    // Each hold stays well under 50 ms of bus time (8).
    for stick in [ddr4, ddr5(0x73), found(0x39, Chip::Xtreem)] {
        for hold in super::sticks::full_frame(&stick) {
            assert!(crate::bus::bus_seconds(&hold, BUS_HZ, OVERHEAD_PER_OP) < 0.05);
        }
    }
    assert_eq!(
        detect::PROBE_GAP,
        Duration::from_millis(1),
        "OpenRGB's 1 ms between addresses (6.3)"
    );
}

#[test]
fn every_stick_is_one_straight_line_whose_direction_is_unknown() {
    let mut rig = Rig::new();
    rig.mock.attach(0x70, ene("DIMM_LED-0103", 4));
    rig.mock.attach(0x39, SimXtreem::new());
    let on = settings(|s| {
        s.ene_ddr4 = true;
        s.xtreem = true;
    });
    let found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::TeamGroup]));
    assert_eq!(found.devices.len(), 2);
    for dev in &found.devices {
        assert_eq!(dev.zones().len(), 1);
        assert_eq!(dev.zones()[0].layout, ZoneLayout::Linear);
        let caps = dev.capabilities();
        assert!(
            caps.notes.iter().any(|n| n.contains("LED 1 sits")),
            "{:?}",
            caps.notes
        );
        assert!(caps.notes.iter().any(|n| n.contains("Experimental")));
        assert!(dev.sleep_lighting().note.is_some());
        assert_eq!(dev.resend(), candela_core::Resend::SLOW);
    }
    // In the list's order: 0x70 before 0x39.
    let leds: Vec<usize> = found
        .devices
        .iter()
        .map(|d| d.zones()[0].led_count)
        .collect();
    assert_eq!(leds, [4, 15]);
}

#[test]
fn the_switches_are_off_by_default_and_each_has_its_warning() {
    let s: crate::SmbusSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(s.dram_lighting, DramSettings::default());
    assert!(!s.dram_lighting.any());
    let s: crate::SmbusSettings =
        serde_json::from_str(r#"{"dram_lighting":{"ene_ddr5":true,"ene_ddr4_move":true}}"#)
            .unwrap();
    assert!(s.dram_lighting.ene_ddr5 && s.dram_lighting.ene_ddr4_move && !s.dram_lighting.ene_ddr4);
    let only_move = settings(|s| s.ene_ddr4_move = true);
    assert!(!only_move.any(), "the move alone finds nothing");
    for switch in SWITCHES {
        assert_eq!(
            DramSettings::default().get(switch.key),
            Some(false),
            "{}",
            switch.key
        );
        assert!(switch.warning.len() > 100, "{}", switch.key);
        assert!(!switch.devices.is_empty());
    }
    let keys: Vec<&str> = SWITCHES.iter().map(|s| s.key).collect();
    assert_eq!(
        keys,
        [
            "ene_ddr5",
            "ene_ddr4",
            "ene_ddr4_move",
            "xtreem",
            "kingston",
            "corsair_ddr4"
        ]
    );
    let mv = &SWITCHES[2];
    assert_eq!(mv.needs, Some("ene_ddr4"));
    for words in ["switched off", "can't undo", "sleep"] {
        assert!(mv.warning.contains(words), "{words}");
    }
    // Before wave 2 the Kingston switch said it never writes; now it says it
    // writes only after reads alone, and still colours only.
    for words in ["reads alone", "still colours", "FURY CTRL", "register chip"] {
        assert!(SWITCHES[4].warning.contains(words), "{words}");
    }
    // Turning a switch on asks for a search; turning one off doesn't.
    let ene = settings(|s| s.ene_ddr4 = true);
    assert!(ene.turned_on_since(&DramSettings::default()));
    assert!(!DramSettings::default().turned_on_since(&ene));
}

#[test]
fn the_bus_is_opened_only_for_this_drivers_addresses() {
    let all = addresses();
    assert!(all.iter().all(|&a| a < p::FIRST_FORBIDDEN));
    for a in [0x18, 0x30, 0x36, 0x37, 0x40, 0x48, 0x4E, 0x4F, 0x69] {
        assert!(!all.contains(&a), "0x{a:02X}");
    }
    for a in [0x27, 0x39, 0x3D, 0x50, 0x57, 0x58, 0x67, 0x70, 0x77] {
        assert!(all.contains(&a), "0x{a:02X}");
    }
    // A search's handle: only its families' addresses.
    let f = detect::Families {
        ene_ddr5: true,
        ..detect::Families::default()
    };
    assert_eq!(
        detect::addresses(Memory::Ddr5, &f, false),
        (0x70..=0x77).collect::<Vec<_>>()
    );
    let f = detect::Families {
        kingston: true,
        ..detect::Families::default()
    };
    assert_eq!(
        detect::addresses(Memory::Ddr4, &f, true),
        (0x50..=0x5F).collect::<Vec<_>>()
    );
    let f = detect::Families {
        ene_ddr4: true,
        power_on: true,
        ..detect::Families::default()
    };
    let list = detect::addresses(Memory::Ddr4, &f, false);
    assert!(
        !list.contains(&0x4F)
            && !list.contains(&0x66)
            && !list.contains(&0x67)
            && list.contains(&0x77)
    );
    // 0x77 only when every filled slot holds an ENE maker's stick (section 11).
    let f = detect::Families { power_on: false, ..f };
    assert!(!detect::addresses(Memory::Ddr4, &f, false).contains(&0x77));
}

// ---------------------------------------------------------------------------
// The makers' sources (5.5)

/// A raw SMBIOS table as Windows gives it: an 8-byte header, type 17 structures
/// for `sticks` (memory type, maker, part, maker id), the end structure.
fn smbios(sticks: &[(u8, &str, &str, [u8; 2])]) -> Vec<u8> {
    let mut raw = vec![0u8; 8];
    for (i, (kind, maker, part, id)) in sticks.iter().enumerate() {
        let mut s = vec![0u8; 0x2E];
        s[0] = 17;
        s[1] = 0x2E;
        s[2] = i as u8;
        s[0x08..0x0A].copy_from_slice(&64u16.to_le_bytes());
        s[0x0A..0x0C].copy_from_slice(&64u16.to_le_bytes());
        s[0x0C..0x0E].copy_from_slice(&8192u16.to_le_bytes());
        s[0x0E] = 0x09;
        s[0x10] = 1;
        s[0x12] = *kind;
        s[0x13..0x15].copy_from_slice(&0x4080u16.to_le_bytes());
        s[0x17] = 2;
        s[0x1A] = 3;
        s[0x2C] = id[0];
        s[0x2D] = id[1];
        raw.extend(s);
        for text in [format!("DIMM_A{i}"), maker.to_string(), part.to_string()] {
            raw.extend(text.as_bytes());
            raw.push(0);
        }
        raw.push(0);
    }
    // An empty slot (size 0) and the end.
    let mut empty = vec![0u8; 0x2E];
    empty[0] = 17;
    empty[1] = 0x2E;
    raw.extend(empty);
    raw.extend([0, 0]);
    raw.extend([127, 4, 0, 0, 0, 0]);
    raw
}

#[test]
fn the_memory_table_gives_type_maker_part_and_maker_id() {
    let raw = smbios(&[
        (0x22, "G Skill Intl", "F5-6000J3038F16G", [0x04, 0xCD]),
        (0x22, "Kingston", "KF560C36BBEA-16", [0, 0]),
    ]);
    let devices = makers::memory_devices(&raw);
    assert_eq!(
        devices,
        [
            MemoryDevice {
                slot: "DIMM_A0".into(),
                memory_type: 0x22,
                maker: "G Skill Intl".into(),
                part: "F5-6000J3038F16G".into(),
                maker_id: Some([0x04, 0xCD]),
                kind: PLAIN_DIMM,
            },
            MemoryDevice {
                slot: "DIMM_A1".into(),
                memory_type: 0x22,
                maker: "Kingston".into(),
                part: "KF560C36BBEA-16".into(),
                maker_id: None,
                kind: PLAIN_DIMM,
            },
        ]
    );
    let b = board_from(&raw);
    assert_eq!(b.memory(), Some(Memory::Ddr5));
    assert!(b.names(Maker::GSkill) && b.names(Maker::Kingston) && !b.names(Maker::Klevv));
    assert!(!b.every_slot(|s| s.is(Maker::GSkill)));
    // Truncated or empty tables give nothing, without a panic.
    for cut in [0, 7, 8, 20, raw.len() / 2] {
        let _ = makers::memory_devices(&raw[..cut]);
    }
    assert!(makers::memory_devices(&[]).is_empty());
}

fn board_from(raw: &[u8]) -> Board {
    super::board(Some(raw), Default::default())
}

#[test]
fn the_pawnio_notice_names_only_sticks_a_switched_on_family_drives() {
    let ddr5 = smbios(&[
        (0x22, "G Skill Intl", "PART-A", [0x04, 0xCD]),
        (0x22, "Kingston", "PART-B", [0, 0]),
    ]);
    assert!(
        driven_sticks(&ddr5, &DramSettings::default()).is_empty(),
        "every switch off"
    );
    let on = DramSettings {
        ene_ddr5: true,
        kingston: true,
        ..DramSettings::default()
    };
    // Kingston sticks only when every filled slot is Kingston's (before wave 2:
    // never, they were only recognised).
    assert_eq!(driven_sticks(&ddr5, &on), ["G Skill Intl PART-A"]);
    let kingston = smbios(&[
        (0x22, "Kingston", "PART-B", [0x01, 0x98]),
        (0x22, "Kingston", "PART-B", [0x01, 0x98]),
    ]);
    assert_eq!(driven_sticks(&kingston, &on), ["Kingston PART-B"]);
    // The DDR4 families drive nothing on a DDR5 board.
    let ddr4_only = DramSettings {
        ene_ddr4: true,
        xtreem: true,
        ..DramSettings::default()
    };
    assert!(driven_sticks(&ddr5, &ddr4_only).is_empty());
    // A kit is named once.
    let team = smbios(&[
        (0x1A, "TeamGroup", "PART-C", [0x04, 0xEF]),
        (0x1A, "TeamGroup", "PART-C", [0x04, 0xEF]),
    ]);
    let xtreem = DramSettings {
        xtreem: true,
        ..DramSettings::default()
    };
    assert_eq!(driven_sticks(&team, &xtreem), ["TeamGroup PART-C"]);
    assert!(driven_sticks(&[1, 2, 3], &on).is_empty());
}

#[test]
fn maker_ids_and_names() {
    assert_eq!(
        makers::maker_of_id([0x04, 0xCD], Some(Memory::Ddr4)),
        Some(Maker::GSkill)
    );
    assert_eq!(makers::maker_of_id([0x04, 0x4D], None), Some(Maker::GSkill));
    assert_eq!(
        makers::maker_of_id([0x04, 0xEF], Some(Memory::Ddr4)),
        Some(Maker::TeamGroup)
    );
    assert_eq!(
        makers::maker_of_id([0x01, 0x98], Some(Memory::Ddr4)),
        Some(Maker::Kingston)
    );
    assert_eq!(
        makers::maker_of_id([0x30, 0x10], Some(Memory::Ddr5)),
        Some(Maker::Kingston)
    );
    assert_eq!(
        makers::maker_of_id([0x30, 0x12], Some(Memory::Ddr5)),
        Some(Maker::Kingston)
    );
    assert_eq!(
        makers::maker_of_id([0x30, 0x12], Some(Memory::Ddr4)),
        None,
        "a DDR5 id"
    );
    assert_eq!(
        makers::maker_of_id([0x02, 0x9E], Some(Memory::Ddr5)),
        Some(Maker::Corsair)
    );
    assert_eq!(makers::maker_of_id([0x04, 0xCB], Some(Memory::Ddr5)), None);
    assert_eq!(makers::maker_of_id([0x85, 0x02], Some(Memory::Ddr4)), Some(Maker::Patriot));
    for (text, maker) in [
        ("G Skill Intl", Some(Maker::GSkill)),
        ("G.SKILL", Some(Maker::GSkill)),
        ("Team Group Inc.", Some(Maker::TeamGroup)),
        ("GeIL", Some(Maker::Geil)),
        ("KLEVV", Some(Maker::Klevv)),
        ("Essencore", Some(Maker::Klevv)),
        ("Kingston", Some(Maker::Kingston)),
        // Before wave 2 "HyperX" named a maker of its own (question 44 dropped it),
        // and Micron none (question 46).
        ("HyperX", None),
        ("Corsair", Some(Maker::Corsair)),
        ("Micron Technology", Some(Maker::Crucial)),
        ("Crucial", Some(Maker::Crucial)),
        ("Patriot Memory", Some(Maker::Patriot)),
        ("", None),
    ] {
        assert_eq!(makers::maker_of_text(text), maker, "{text}");
    }
}

#[test]
fn the_kernels_spd_files_give_type_maker_part_and_slot() {
    let mut ddr4 = vec![0u8; 512];
    ddr4[2] = 0x0C;
    ddr4[3] = 0x02;
    ddr4[0x140] = 0x04;
    ddr4[0x141] = 0xCD;
    ddr4[0x149..0x149 + 16].copy_from_slice(b"F4-3600C16-8GTZR");
    let s = makers::spd_file(&ddr4, 0x52).unwrap();
    assert_eq!(s.memory, Some(Memory::Ddr4));
    assert_eq!(s.by_id, Some(Maker::GSkill));
    assert_eq!(s.part, "F4-3600C16-8GTZR");
    assert_eq!(s.spd, Some(0x52));
    assert_eq!(s.kingston_pair, None);
    assert_eq!(s.module_type, Some(0x02));

    let mut ddr5 = vec![0u8; 1024];
    ddr5[2] = 0x12;
    ddr5[3] = 0x02;
    ddr5[0x200] = 0x01;
    ddr5[0x201] = 0x98;
    ddr5[0x209..0x209 + 15].copy_from_slice(b"KF560C32RSA-16 ");
    ddr5[0x243] = 0;
    ddr5[0x244] = 0x11;
    let s = makers::spd_file(&ddr5, 0x51).unwrap();
    assert_eq!(
        (s.memory, s.by_id, s.part.as_str()),
        (Some(Memory::Ddr5), Some(Maker::Kingston), "KF560C32RSA-16")
    );
    assert_eq!(s.kingston_pair, Some((0, 0x11)));
    assert_eq!(
        p::kingston_spd_pair(0, 0x11),
        Some("Kingston FURY Renegade RGB DDR5")
    );
    assert_eq!(p::kingston_spd_pair(0, 0x10), None);
    assert_eq!(p::kingston_spd_pair(4, 0x11), None);

    let b = Board {
        table: Vec::new(),
        files: vec![
            s.clone(),
            Stick {
                spd: Some(0x53),
                ..s
            },
        ],
        unread: Vec::new(),
    };
    assert_eq!(b.slots(), Some(vec![1, 3]));
    assert_eq!(b.hids_of(Maker::Kingston), [1, 3]);
    assert!(
        b.every_slot(|s| s.is(Maker::Kingston)),
        "the files stand in for the table"
    );

    // Not an SPD file, or not at an SPD address.
    assert!(makers::spd_file(&[0, 0, 0x0B], 0x50).is_none());
    assert!(makers::spd_file(&ddr4, 0x58).is_none());
    assert!(makers::spd_file(&ddr4[..0x100], 0x50).is_none());
    assert_eq!(makers::device_address("1-0051", 1), Some(0x51));
    assert_eq!(makers::device_address("2-0051", 1), None);
    assert_eq!(makers::device_address("i2c-1", 1), None);
}

// ---------------------------------------------------------------------------
// Kingston FURY and HyperX (wave 2: section 14, questions 42-46; G17-G19)

/// A rig with one Kingston DDR5 stick at 0x61 (its hub at 0x51), found and
/// started: what G17 starts from.
fn kingston_rig(chip: &SimKingston) -> (Rig, Box<dyn Device>) {
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    rig.mock.attach(0x61, chip.clone());
    let on = settings(|s| s.kingston = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::Kingston]));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    let mut dev = found.devices.remove(0);
    dev.start().unwrap();
    rig.mock.take_log();
    (rig, dev)
}

/// The writes of one Kingston bracket at `addr`: begin, `regs`, end.
fn bracket(addr: u8, regs: &[(u8, u8)]) -> Vec<String> {
    let mut out = vec![format!("W {addr:02X}: 08 53")];
    out.extend(regs.iter().map(|(r, v)| format!("W {addr:02X}: {r:02X} {v:02X}")));
    out.push(format!("W {addr:02X}: 08 44"));
    out
}

/// The first frame of 7.3 at `addr`: live colours, brightness 100, `colors`.
fn first_frame(addr: u8, colors: &[[u8; 3]]) -> Vec<String> {
    let mut regs = vec![(0x09, 0x10), (0x20, 0x64)];
    for (i, rgb) in colors.iter().enumerate() {
        for (j, &b) in rgb.iter().enumerate() {
            regs.push((0x50 + (3 * i + j) as u8, b));
        }
    }
    bracket(addr, &regs)
}

fn rgbs(colors: &[Rgb]) -> Vec<[u8; 3]> {
    colors.iter().map(|c| [c.r, c.g, c.b]).collect()
}

#[test]
fn g17_a_kingston_stick_gets_its_frames_in_brackets_and_its_own_effect_back() {
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    let chip = kingston(0x11);
    rig.mock.attach(0x61, chip.clone());
    let on = settings(|s| s.kingston = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::Kingston]));
    let dev = &mut found.devices[0];
    assert_eq!(dev.zones()[0].led_count, 12);
    assert!(rig.mock.log().iter().all(|op| !op.is_write()), "nothing written during the search");
    rig.mock.take_log();
    // Start: reads only, the effect and the brightness (G17's first lines).
    dev.start().unwrap();
    assert_eq!(rig.take_log(), lines(&["RW 61: 09", "RW 61: 20"]));
    // The first frame: begin, live colours, brightness 100, all 36 colours, end.
    let mut frame = vec![rgb(0, 0, 0); 12];
    frame[0] = rgb(0xFF, 0, 0);
    dev.write_frame(&frame).unwrap();
    let golden = first_frame(0x61, &rgbs(&frame));
    assert_eq!(golden.len(), 2 + 2 + 36);
    assert_eq!(golden[3], "W 61: 50 FF");
    assert_eq!(golden[38], "W 61: 73 00");
    assert_eq!(rig.take_log(), golden);
    // A later frame, LED 1 to green: only the register that changed.
    frame[1] = rgb(0, 0xFF, 0);
    dev.write_frame(&frame).unwrap();
    assert_eq!(rig.take_log(), bracket(0x61, &[(0x54, 0xFF)]));
    // The same frame again: nothing at all (no begin that might store).
    dev.write_frame(&frame).unwrap();
    assert!(rig.take_log().is_empty());
    // The hand-back: the effect and the brightness read at start, in one bracket.
    dev.stop().unwrap();
    assert_eq!(rig.take_log(), bracket(0x61, &[(0x09, 0x01), (0x20, 0x50)]));
    assert_eq!((chip.reg(0x09), chip.reg(0x20), chip.reg(0x08)), (0x01, 80, 0x44));
    // Stopped once: not again.
    dev.stop().unwrap();
    assert!(rig.take_log().is_empty());
}

#[test]
fn a_kingston_ddr4_stick_has_ten_leds_and_colours_up_to_0x6d() {
    let mut rig = Rig::new();
    rig.mock.attach(0x52, ddr4_spd());
    let chip = kingston(0x23);
    rig.mock.attach(0x5A, chip.clone());
    let on = settings(|s| s.kingston = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::Kingston]));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    let dev = &mut found.devices[0];
    assert_eq!(dev.info().name, "Kingston FURY Beast RGB DDR4 (0x5A)");
    assert_eq!(dev.zones()[0].led_count, 10);
    dev.start().unwrap();
    rig.mock.take_log();
    let frame = vec![rgb(1, 2, 3); 10];
    dev.write_frame(&frame).unwrap();
    let log = rig.take_log();
    assert_eq!(log, first_frame(0x5A, &rgbs(&frame)));
    assert_eq!(log[log.len() - 2], "W 5A: 6D 03");
    dev.stop().unwrap();
    assert_eq!(rig.take_log(), bracket(0x5A, &[(0x09, 0x01), (0x20, 0x50)]));
}

/// 2.4.6: a stick that showed another program's per-LED colours (effect 0x10) gets
/// them back, the ones that differ from Candela's last frame.
#[test]
fn a_kingston_stick_that_showed_per_led_colours_gets_them_back() {
    let chip = kingston(0x11);
    chip.set(0x09, 0x10);
    for reg in 0x50..=0x73 {
        chip.set(reg, reg);
    }
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    rig.mock.attach(0x61, chip.clone());
    let on = settings(|s| s.kingston = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::Kingston]));
    let dev = &mut found.devices[0];
    rig.mock.take_log();
    dev.start().unwrap();
    let mut reads = lines(&["RW 61: 09", "RW 61: 20"]);
    reads.extend((0x50..=0x73).map(|r| format!("RW 61: {r:02X}")));
    assert_eq!(rig.take_log(), reads);
    // LED 0 keeps what the other program gave it: the hand-back leaves it out.
    let mut frame = vec![rgb(0, 0, 0); 12];
    frame[0] = rgb(0x50, 0x51, 0x52);
    dev.write_frame(&frame).unwrap();
    rig.mock.take_log();
    dev.stop().unwrap();
    let mut regs: Vec<(u8, u8)> = (0x53..=0x73).map(|r| (r, r)).collect();
    regs.push((0x20, 0x50));
    assert_eq!(rig.take_log(), bracket(0x61, &regs), "no effect write: it was 0x10 already");
    for reg in 0x50..=0x73 {
        assert_eq!(chip.reg(reg), reg);
    }
}

/// 2.4.5: effects 0x03, 0x04 and 0x13 can leave the stick refusing other modes
/// until a power-off, and 4.2.1 doesn't name 0x0C: none is written back; the stick
/// keeps live colours, and gets its brightness back.
#[test]
fn an_effect_that_can_lock_the_stick_is_never_written_back() {
    for effect in [0x03, 0x04, 0x13, 0x0C] {
        let chip = kingston(0x11);
        chip.set(0x09, effect);
        let (rig, mut dev) = kingston_rig(&chip);
        dev.write_frame(&[rgb(9, 9, 9); 12]).unwrap();
        rig.mock.take_log();
        dev.stop().unwrap();
        let log = rig.take_log();
        assert!(log.iter().all(|l| !l.starts_with("W 61: 09")), "{effect:02X}: {log:?}");
        assert!(log.contains(&"W 61: 20 50".to_string()), "{effect:02X}: {log:?}");
        assert_eq!(chip.reg(0x09), 0x10, "{effect:02X}");
    }
}

/// Section 14, question 42, and G19: each identity word up to three times, then
/// the stick stays dark, with nothing written and one note.
#[test]
fn kingston_identity_words_are_tried_three_times_and_never_after_a_write() {
    let on = settings(|s| s.kingston = true);
    let b = board(Memory::Ddr5, &[Maker::Kingston]);
    for (failures, lit) in [(0, true), (2, true), (3, false)] {
        let mut rig = Rig::new();
        rig.mock.attach(0x51, hub(0x00));
        let chip = kingston(0x11);
        chip.fail_reads(failures);
        rig.mock.attach(0x61, chip);
        let found = rig.detect(&on, &b);
        assert_eq!(found.devices.len(), usize::from(lit), "{failures}: {:?}", found.notes);
        let first = rig.log().iter().filter(|l| *l == "RW 61: 01").count();
        assert_eq!(first, (failures as usize + 1).min(3), "{failures}");
        assert!(rig.mock.log().iter().all(|op| !op.is_write()), "{failures}");
        assert_eq!(
            found.notes.iter().any(|n| n
                == "Memory stick lighting: Kingston's identity couldn't be read without a write at 0x61; Candela \
                    sends nothing there."),
            !lit,
            "{failures}: {:?}",
            found.notes
        );
    }
}

/// 7.3: a write is tried five times; then the bracket's end goes out, the stick
/// gets nothing more until the next search, and the log has one line about it.
#[test]
fn a_kingston_write_that_fails_five_times_ends_the_bracket_and_gives_the_stick_up() {
    for failing in [0x50, 0x08] {
        let chip = kingston(0x11);
        let (mut rig, mut dev) = kingston_rig(&chip);
        let mut frame = vec![rgb(0, 0, 0); 12];
        dev.write_frame(&frame).unwrap();
        rig.mock.take_log();
        chip.fail_writes(failing, 5);
        frame[0] = rgb(7, 0, 0);
        let err = dev.write_frame(&frame).unwrap_err();
        assert!(err.to_string().contains("failed five times"), "{err}");
        let mut golden = Vec::new();
        if failing == 0x50 {
            golden.push("W 61: 08 53".to_string());
        }
        let tried = if failing == 0x50 { "W 61: 50 07" } else { "W 61: 08 53" };
        golden.extend(std::iter::repeat_n(tried.to_string(), 5));
        golden.push("W 61: 08 44".into());
        assert_eq!(rig.take_log(), golden, "{failing:02X}");
        // Nothing more: no frame, no start, no hand-back.
        assert!(dev.write_frame(&frame).is_err());
        assert!(dev.start().is_err());
        dev.stop().unwrap();
        assert!(rig.take_log().is_empty());
        // A search that only tests the sticks found before leaves it out...
        let on = settings(|s| s.kingston = true);
        let b = board(Memory::Ddr5, &[Maker::Kingston]);
        let found = rig.detect(&on, &b);
        assert!(found.devices.is_empty());
        assert!(found.notes.iter().any(|n| n.contains("failed five times")), "{:?}", found.notes);
        assert!(rig.take_log().iter().all(|l| !l.contains("61")));
        // ... and a new search tries it again.
        ask_new_search_on(&mut rig.run);
        let found = rig.detect(&on, &b);
        assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    }
}

/// 7.5 and the decisions on question 43: an end that an error left out goes first
/// when the stick is taken again. Here a hold meets an abandoned SMBus mutex, so
/// the gate refuses the rest of the bracket until the identity passed again.
#[test]
fn an_end_left_out_goes_first_when_the_stick_is_taken_again() {
    let chip = kingston(0x11);
    let (rig, mut dev) = kingston_rig(&chip);
    let mut frame = vec![rgb(0, 0, 0); 12];
    dev.write_frame(&frame).unwrap();
    rig.mock.take_log();
    rig.mock.abandon_mutex();
    frame[0] = rgb(5, 0, 0);
    dev.write_frame(&frame).unwrap();
    let log = rig.take_log();
    let identity = lines(&["RW 61: 01", "RW 61: 02", "RW 61: 03", "RW 61: 04", "RW 61: 06"]);
    let mut golden = identity.clone();
    golden.push("W 61: 08 44".into());
    golden.extend(first_frame(0x61, &rgbs(&frame)));
    assert_in_order(&log, &golden);
    let ended = log.iter().position(|l| l == "W 61: 08 44").unwrap();
    assert!(
        log[..ended].iter().all(|l| !l.starts_with("W 61: 5") && !l.starts_with("W 61: 09")),
        "nothing but the end before the identity passed again: {log:?}"
    );
    assert_eq!(chip.reg(0x08), 0x44);
    // An end the bus didn't take: it goes again before the next begin, and
    // before the hand-back's.
    for then_stop in [false, true] {
        let chip = kingston(0x11);
        let (rig, mut dev) = kingston_rig(&chip);
        dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
        let once = Arc::new(std::sync::atomic::AtomicBool::new(true));
        rig.mock.set_hook(move |op| {
            let end = matches!(op, Op::WriteByteData { cmd: 0x08, value: 0x44, .. });
            (end && once.swap(false, std::sync::atomic::Ordering::SeqCst)).then_some(Err(DeviceError::Disconnected))
        });
        assert!(dev.write_frame(&[rgb(1, 1, 1); 12]).is_err());
        rig.mock.clear_hook();
        rig.mock.take_log();
        if then_stop {
            dev.stop().unwrap();
            let mut golden = lines(&["W 61: 08 44"]);
            golden.extend(bracket(0x61, &[(0x09, 0x01), (0x20, 0x50)]));
            assert_eq!(rig.take_log(), golden);
        } else {
            let frame = vec![rgb(2, 2, 2); 12];
            dev.write_frame(&frame).unwrap();
            let mut golden = lines(&["W 61: 08 44"]);
            golden.extend(first_frame(0x61, &rgbs(&frame)));
            assert_eq!(rig.take_log(), golden, "after an error the next frame sends everything again");
        }
    }
}

#[test]
fn a_kingston_stick_is_identified_again_and_given_a_whole_frame_after_a_wake_up() {
    let chip = kingston(0x11);
    let (mut rig, mut dev) = kingston_rig(&chip);
    let frame = vec![rgb(3, 2, 1); 12];
    dev.write_frame(&frame).unwrap();
    rig.mock.take_log();
    // The worker after a wake-up: stop, then start.
    rig.run.woke(Instant::now());
    dev.stop().unwrap();
    assert!(rig.take_log().is_empty(), "no hand-back before the identity passed again");
    dev.start().unwrap();
    assert_eq!(rig.take_log(), lines(&["RW 61: 01", "RW 61: 02", "RW 61: 03", "RW 61: 04", "RW 61: 06"]));
    dev.write_frame(&frame).unwrap();
    assert_eq!(rig.take_log(), first_frame(0x61, &rgbs(&frame)), "the whole frame again");
    // It still hands back what it showed before Candela first took it.
    dev.stop().unwrap();
    assert_eq!(rig.take_log(), bracket(0x61, &[(0x09, 0x01), (0x20, 0x50)]));
    // A stick that answers another model now is left alone.
    let chip = kingston(0x11);
    let (mut rig, mut dev) = kingston_rig(&chip);
    rig.run.woke(Instant::now());
    dev.stop().unwrap();
    chip.set(0x06, 0x10);
    assert!(dev.start().is_err());
    assert!(rig.mock.log().iter().all(|op| !op.is_write()));
}

/// 7.3: one stick at a time; a stick's begin is answered by its end before the
/// next stick's begin.
#[test]
fn kingston_brackets_of_a_kit_never_interleave() {
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    rig.mock.attach(0x53, hub(0x00));
    rig.mock.attach(0x61, kingston(0x11));
    rig.mock.attach(0x63, kingston(0x11));
    let on = settings(|s| s.kingston = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::Kingston; 2]));
    assert_eq!(found.devices.len(), 2, "{:?}", found.notes);
    for dev in &mut found.devices {
        dev.start().unwrap();
    }
    rig.mock.take_log();
    std::thread::scope(|s| {
        for dev in &mut found.devices {
            s.spawn(move || {
                for n in 0..30u8 {
                    dev.write_frame(&[rgb(n, n, n); 12]).unwrap();
                }
            });
        }
    });
    let mut open: Option<u8> = None;
    let mut brackets = 0;
    for op in rig.mock.log() {
        let Op::WriteByteData { addr, cmd, value } = op else { continue };
        match (cmd, value) {
            (0x08, 0x53) => {
                assert_eq!(open, None, "a begin at 0x{addr:02X} inside another bracket");
                open = Some(addr);
                brackets += 1;
            }
            (0x08, 0x44) => {
                assert_eq!(open, Some(addr));
                open = None;
            }
            _ => assert_eq!(open, Some(addr), "a write outside its own bracket"),
        }
    }
    assert_eq!(brackets, 60);
}

/// 7.3: at most one frame a second for the whole kit, each stick once a round.
#[test]
fn the_kit_takes_at_most_one_frame_a_second() {
    assert_eq!(kingston::KIT_GAP, Duration::from_secs(1));
    assert_eq!(kingston::WAIT, Duration::from_millis(15));
    assert_eq!((kingston::READ_TRIES, kingston::WRITE_TRIES), (3, 5));
    let gap = kingston::KIT_GAP;
    let t = Instant::now();
    let ms = Duration::from_millis;
    let mut round = kingston::Round::default();
    assert_eq!(round.wait_for(0x61, t, gap), None, "the first frame goes at once");
    round.enter(0x61, t, gap);
    assert_eq!(round.wait_for(0x63, t + ms(10), gap), None, "the kit's other stick, same round");
    round.enter(0x63, t + ms(10), gap);
    assert_eq!(round.wait_for(0x61, t + ms(400), gap), Some(ms(600)));
    assert_eq!(round.wait_for(0x63, t + ms(999), gap), Some(ms(1)));
    assert_eq!(round.wait_for(0x61, t + ms(1000), gap), None);
    round.enter(0x61, t + ms(1200), gap);
    assert_eq!(round.wait_for(0x63, t + ms(1300), gap), None, "a new round");
    assert_eq!(round.wait_for(0x61, t + ms(1300), gap), Some(ms(900)));
    // The kit waits as long as it takes.
    let kit = kingston::Kit::new(Duration::ZERO, ms(40));
    let start = Instant::now();
    drop(kit.frame(0x61));
    drop(kit.frame(0x61));
    assert!(start.elapsed() >= ms(40));
}

/// Kingston sticks take still colours only (2.4.4: what the chip keeps over a
/// power cut isn't known), never resent, and don't count in the bus's frame rate.
#[test]
fn kingston_sticks_take_still_colours_only() {
    let chip = kingston(0x11);
    let (_rig, dev) = kingston_rig(&chip);
    let caps = dev.capabilities();
    assert_eq!(caps.output.still(), Some(kingston::KIT_GAP));
    assert_eq!(dev.still_wear(), candela_core::StillWear::MAY_STORE);
    assert_eq!(dev.resend(), candela_core::Resend::NEVER);
    assert!(caps.notes.iter().any(|n| n.contains("FURY CTRL")), "{:?}", caps.notes);
    let ddr5 = found(0x73, Chip::EneDdr5 { leds: 8 });
    let kingston = found(0x61, Chip::Kingston { ddr5: true, model: 0x11 });
    assert_eq!(frame_rate(&[ddr5.clone(), kingston]), frame_rate(&[ddr5]));
}

/// A Kingston stick as [`kingston_gate`] makes it, and what a test needs
/// around it.
struct KingstonGate {
    mock: MockBus,
    chip: SimKingston,
    epoch: Arc<AtomicU64>,
    session: Arc<Session>,
    port: Port,
    addr: u8,
}

/// A Kingston DDR5 (or DDR4) stick identified through a detection port, and its
/// own port, with its effect read at start: the gate as a lit stick meets it.
fn kingston_port(memory: Memory, start_effect: u8) -> (Arc<Session>, Port, u8) {
    let g = kingston_gate(memory, start_effect);
    (g.session, g.port, g.addr)
}

fn kingston_gate(memory: Memory, start_effect: u8) -> KingstonGate {
    let ddr5 = memory == Memory::Ddr5;
    let (addr, model, n) = if ddr5 { (0x61, 0x11, 1) } else { (0x58, 0x23, 0) };
    let mock = MockBus::new("test memory SMBus");
    let chip = kingston(model);
    chip.set(0x09, start_effect);
    mock.attach(addr, chip.clone());
    let bus = SharedBus::spawn_memory(Box::new(mock.clone()), &addresses()).unwrap();
    let rules = Rules {
        board: Some(memory),
        kingston: true,
        ..Rules::default()
    };
    let epoch: Arc<AtomicU64> = Arc::default();
    let s = Session::new(rules, Arc::clone(&epoch), 0);
    s.allow_kingston(n);
    let detect = Port::new(&bus, Arc::clone(&s), Scope::Detect, &[addr]);
    let kit = kingston::Kit::new(Duration::ZERO, Duration::ZERO);
    assert_eq!(kingston::identity(&detect, addr, &kit, &|| false), kingston::Identity::Fury(model));
    // Nothing is written before the identity counts.
    assert!(refused(&s, Scope::Stick(addr), &[write_byte(addr, 0x08, 0x53)]));
    s.verify(addr, Chip::Kingston { ddr5, model });
    let port = Port::new(&bus, Arc::clone(&s), Scope::Stick(addr), &[addr]);
    port.one(p::read_word(addr, 0x09)).unwrap();
    // The whole start read passed (here the effect alone): its value is kept.
    assert_eq!(s.keep_start(addr), Some(start_effect));
    KingstonGate { mock, chip, epoch, session: s, port, addr }
}

/// Section 14, question 43, and G19: what the gate lets through to a Kingston
/// stick, and everything it refuses.
#[test]
fn g19_the_gate_lets_a_kingston_stick_have_only_its_frame() {
    for memory in [Memory::Ddr5, Memory::Ddr4] {
        let (s, port, a) = kingston_port(memory, 0x01);
        let me = Scope::Stick(a);
        let ok = |op: Op| !refused(&s, me, &[op]);
        let last = if memory == Memory::Ddr5 { 0x73 } else { 0x6D };
        // Outside a bracket: the begin and the end only.
        assert!(ok(write_byte(a, 0x08, 0x53)) && ok(write_byte(a, 0x08, 0x44)));
        for (cmd, value) in [(0x09, 0x10), (0x20, 0x64), (0x50, 0xFF), (last, 0)] {
            assert!(!ok(write_byte(a, cmd, value)), "{cmd:02X} outside a bracket");
        }
        port.send(vec![write_byte(a, 0x08, 0x53)]).unwrap();
        // Inside: live colours, the effect read at start, brightness 0-100, colours.
        for (cmd, value) in [
            (0x09, 0x10),
            (0x09, 0x01),
            (0x20, 0),
            (0x20, 100),
            (0x50, 0xFF),
            (last, 0x00),
            (0x08, 0x44),
        ] {
            assert!(ok(write_byte(a, cmd, value)), "{memory:?} {cmd:02X} {value:02X}");
        }
        // Never: the sync registers, other effects, brightness over 100, past the
        // last colour, other values at the bracket, any other register.
        for (cmd, value) in [
            (0x0B, 0x00),
            (0x0B, 0x01),
            (0x27, 0x00),
            (0x27, 0x10),
            (0x09, 0x00),
            (0x09, 0x02),
            (0x09, 0x03),
            (0x09, 0x04),
            (0x09, 0x11),
            (0x09, 0x13),
            (0x09, 0x14),
            (0x09, 0xFF),
            (0x20, 101),
            (0x20, 0xFF),
            (last + 1, 0),
            (0x74, 0),
            (0x4F, 0),
            (0x08, 0x00),
            (0x08, 0x10),
            (0x01, b'F'),
            (0x06, 0x11),
            (0x0C, 0x00),
            (0x30, 0x00),
            (0xFF, 0x00),
        ] {
            assert!(!ok(write_byte(a, cmd, value)), "{memory:?} {cmd:02X} {value:02X}");
        }
        for op in every_write(a) {
            assert!(!ok(op.clone()), "{op:?}");
        }
        // From the search, or another stick's port: nothing.
        assert!(refused(&s, Scope::Detect, &[write_byte(a, 0x50, 0xFF)]));
        assert!(refused(&s, Scope::Stick(a + 1), &[write_byte(a, 0x50, 0xFF)]));
        // State reads from its own port only.
        assert!(ok(p::read_word(a, 0x20)) && ok(p::read_word(a, last)));
        assert!(refused(&s, Scope::Detect, &[p::read_word(a, 0x20)]));
        assert!(!ok(p::read_word(a, 0x0B)) && !ok(p::read_word(a, last + 1)));
        port.send(vec![write_byte(a, 0x08, 0x44)]).unwrap();
        assert!(!ok(write_byte(a, 0x50, 0xFF)), "closed again");
    }
}

/// 2.4.6: the effect may be written back only to the start value the gate kept
/// (since the fix round, point 3: once the whole start read passed); an effect
/// that can lock the stick never.
#[test]
fn the_effect_written_back_is_the_one_the_gate_kept() {
    let (s, port, a) = kingston_port(Memory::Ddr5, 0x01);
    port.send(vec![write_byte(a, 0x08, 0x53)]).unwrap();
    port.send(vec![write_byte(a, 0x09, 0x10)]).unwrap();
    // Read again now that it holds 0x10: still 0x01 may go back, 0x10 anyway.
    port.one(p::read_word(a, 0x09)).unwrap();
    assert!(!refused(&s, Scope::Stick(a), &[write_byte(a, 0x09, 0x01)]));
    let (s, port, a) = kingston_port(Memory::Ddr5, 0x13);
    port.send(vec![write_byte(a, 0x08, 0x53)]).unwrap();
    assert!(refused(&s, Scope::Stick(a), &[write_byte(a, 0x09, 0x13)]));
    assert!(!refused(&s, Scope::Stick(a), &[write_byte(a, 0x09, 0x10)]));
}

/// A HyperX chip at 0x27 on a DDR4 board of Kingston sticks in slots 0 and 2,
/// found.
fn hyperx_rig(chip: &SimHyperx) -> (Rig, Detected) {
    hyperx_rig_with(chip, alone())
}

/// [`hyperx_rig`] with the programs `running`.
fn hyperx_rig_with(chip: &SimHyperx, running: Running) -> (Rig, Detected) {
    let mut rig = Rig::new();
    rig.mock.attach(0x50, ddr4_spd());
    rig.mock.attach(0x52, ddr4_spd());
    rig.mock.attach(p::HYPERX, chip.clone());
    let on = settings(|s| s.kingston = true);
    let found = rig.detect_at(&on, &board(Memory::Ddr4, &[Maker::Kingston; 2]), running, Instant::now());
    (rig, found)
}

/// One HyperX LED as G10 writes it: its own start, red, green, blue, brightness.
fn hyperx_led(block: u8, i: u8, [r, g, b]: [u8; 3]) -> Vec<String> {
    let base = block + 3 * i;
    vec![
        "W 27: E1 01".into(),
        format!("W 27: {base:02X} {r:02X}"),
        format!("W 27: {:02X} {g:02X}", base + 1),
        format!("W 27: {:02X} {b:02X}", base + 2),
        format!("W 27: {:02X} 64", base + 0x10),
    ]
}

#[test]
fn g18_the_hyperx_chip_is_identified_lit_per_led_and_handed_back_its_rainbow() {
    let chip = hyperx();
    let (rig, mut found) = hyperx_rig(&chip);
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    let mut golden = lines(&["RW 58: 01", "RW 58: 01", "RW 58: 01", "RW 5A: 01", "RW 5A: 01", "RW 5A: 01", "RB 27"]);
    golden.extend((0xA0..=0xAF).map(|c| format!("R 27: {c:02X}")));
    assert_in_order(&rig.log(), &golden);
    assert!(rig.mock.log().iter().all(|op| !op.is_write()), "the search writes nothing");
    let dev = &mut found.devices[0];
    assert_eq!(dev.info().name, "HyperX / Kingston FURY DDR4 (0x27)");
    assert_eq!(dev.info().vendor, "Kingston");
    let zones: Vec<(String, usize)> = dev.zones().iter().map(|z| (z.name.clone(), z.led_count)).collect();
    assert_eq!(zones, [("Slot 0".to_string(), 5), ("Slot 2".to_string(), 5)]);
    assert!(dev.capabilities().output.max_fps().is_some(), "live colours");
    assert!(dev.sleep_lighting().note.unwrap().contains("rainbow"));
    rig.mock.take_log();
    dev.start().unwrap();
    assert_eq!(rig.take_log(), lines(&["W 27: E1 01", "W 27: E5 21", "W 27: E1 02", "W 27: E1 03"]));
    // G10: the stick in slot 0 (block 0) blue; slot 2's (block 2, from 0x71) dark.
    let mut frame = vec![rgb(0, 0, 0xFF); 5];
    frame.extend([rgb(0, 0, 0); 5]);
    dev.write_frame(&frame).unwrap();
    let mut golden = Vec::new();
    for i in 0..5 {
        golden.extend(hyperx_led(0x11, i, [0, 0, 0xFF]));
    }
    for i in 0..5 {
        golden.extend(hyperx_led(0x71, i, [0, 0, 0]));
    }
    golden.extend(lines(&["W 27: E1 02", "W 27: E1 03"]));
    let log = rig.take_log();
    assert_eq!(log[..10], golden[..10], "G10's first two LEDs");
    assert_eq!(log, golden);
    assert_eq!((chip.reg(0x13), chip.reg(0x21), chip.reg(0x2D)), (0xFF, 100, 100));
    // A later frame: the LED that changed, then the closing pair once.
    frame[9] = rgb(0xFF, 0, 0);
    dev.write_frame(&frame).unwrap();
    let mut golden = hyperx_led(0x71, 4, [0xFF, 0, 0]);
    golden.extend(lines(&["W 27: E1 02", "W 27: E1 03"]));
    assert_eq!(rig.take_log(), golden);
    dev.write_frame(&frame).unwrap();
    assert!(rig.take_log().is_empty());
    // The hand-back: the power-on rainbow.
    dev.stop().unwrap();
    assert_eq!(
        rig.take_log(),
        lines(&["W 27: E1 01", "W 27: E3 05", "W 27: D1 07", "W 27: D2 D0", "W 27: E1 02", "W 27: E1 03"])
    );
}

#[test]
fn the_hyperx_chip_gets_its_mode_and_a_whole_frame_again_after_a_wake_up() {
    let chip = hyperx();
    let (mut rig, mut found) = hyperx_rig(&chip);
    let dev = &mut found.devices[0];
    dev.start().unwrap();
    let frame = vec![rgb(1, 2, 3); 10];
    dev.write_frame(&frame).unwrap();
    rig.mock.take_log();
    rig.run.woke(Instant::now());
    dev.stop().unwrap();
    assert!(rig.take_log().is_empty(), "no hand-back before the identity passed again");
    dev.start().unwrap();
    let mut golden = lines(&["RB 27"]);
    golden.extend((0xA0..=0xAF).map(|c| format!("R 27: {c:02X}")));
    golden.extend(lines(&["W 27: E1 01", "W 27: E5 21", "W 27: E1 02", "W 27: E1 03"]));
    assert_eq!(rig.take_log(), golden);
    dev.write_frame(&frame).unwrap();
    assert_eq!(rig.take_log().len(), 10 * 5 + 2, "every LED again");
}

/// Section 14, question 47, and G19: a chip at 0x27 that doesn't answer each of
/// 0xA0-0xAF with its own number gets nothing, and its sixteen answers are noted.
#[test]
fn g19_a_chip_at_0x27_that_doesnt_answer_its_own_numbers_gets_nothing() {
    let mut one_wrong: [u8; 16] = std::array::from_fn(|n| 0xA0 + n as u8);
    one_wrong[5] = 0x00;
    for (answers, expect) in [([0u8; 16], "A0: 00, A1: 00"), (one_wrong, "A4: A4, A5: 00, A6: A6")] {
        let (rig, found) = hyperx_rig(&SimHyperx::answering(answers));
        assert!(found.devices.is_empty());
        assert!(rig.mock.log().iter().all(|op| !op.is_write()));
        let note = found.notes.iter().find(|n| n.contains("isn't the HyperX chip")).unwrap();
        assert!(note.contains(expect) && note.contains("AF: "), "{note}");
    }
    // Nothing at 0x27 at all: the Kingston places that stayed unread are noted.
    let mut rig = Rig::new();
    rig.mock.attach(0x50, ddr4_spd());
    let found = rig.detect(&settings(|s| s.kingston = true), &board(Memory::Ddr4, &[Maker::Kingston]));
    assert!(found.devices.is_empty());
    assert!(
        found.notes.iter().any(|n| n
            == "Memory stick lighting: Kingston's identity couldn't be read without a write at 0x58, and \
                nothing answered at 0x27; Candela sends nothing there."),
        "{:?}",
        found.notes
    );
}

/// 7.1.6 and section 14, question 44: the gate opens 0x27's test only after the
/// board checks, in their order.
#[test]
fn the_hyperx_test_waits_for_the_board_checks() {
    let rules = Rules {
        board: Some(Memory::Ddr4),
        kingston: true,
        hyperx: true,
        ..Rules::default()
    };
    let presence = [Op::ReadByte { addr: p::HYPERX }];
    for (rules, why) in [
        (Rules { board: Some(Memory::Ddr5), ..rules.clone() }, "DDR4 board"),
        (Rules { hyperx: false, ..rules.clone() }, "names Kingston"),
        (Rules { left_out: true, ..rules.clone() }, "names Kingston"),
    ] {
        let s = Session::new(rules, Arc::default(), 0);
        s.allow_kingston(0);
        s.sign_kingston(0x58, 0x23);
        assert!(s.allow_hyperx(&[0]).unwrap_err().contains(why));
        assert!(refused(&s, Scope::Detect, &presence));
    }
    let s = Session::new(rules.clone(), Arc::default(), 0);
    assert!(refused(&s, Scope::Detect, &presence), "not before the checks");
    assert!(s.allow_hyperx(&[]).unwrap_err().contains("no filled slot"));
    assert!(s.allow_hyperx(&[0]).unwrap_err().contains("wasn't looked for at 0x58"));
    s.allow_kingston(0);
    assert!(s.allow_hyperx(&[0]).unwrap_err().contains("wasn't read at 0x58"));
    s.sign_kingston(0x58, 0x23);
    assert!(s.allow_hyperx(&[0, 4]).unwrap_err().contains("SPD 0x54-0x57"));
    // A Kingston chip that answered: a kit doesn't carry both.
    let both = Session::new(rules.clone(), Arc::default(), 0);
    both.allow_kingston(0);
    both.sign_kingston(0x58, 0x23);
    both.verify(0x58, Chip::Kingston { ddr5: false, model: 0x23 });
    assert!(both.allow_hyperx(&[0]).unwrap_err().contains("doesn't carry both"));
    // All checks hold: the receive byte, then 0xA0-0xAF once it was answered.
    s.allow_hyperx(&[0]).unwrap();
    assert!(!refused(&s, Scope::Detect, &presence));
    assert!(refused(&s, Scope::Detect, &[Op::ReadByteData { addr: p::HYPERX, cmd: 0xA0 }]), "not before the presence");
    // Never the move's write to 0x27, nor anything at 0x27 before the identity.
    assert!(refused(&s, Scope::Detect, &[write_byte(p::HYPERX, 0x82, 0xF0)]));
    assert!(refused(&s, Scope::Stick(p::HYPERX), &[write_byte(p::HYPERX, 0xE1, 0x01)]));
}

/// The HyperX chip for slots 0 and 1, identified through a port.
fn hyperx_session() -> Arc<Session> {
    let mock = MockBus::new("test memory SMBus");
    mock.attach(p::HYPERX, hyperx());
    let bus = SharedBus::spawn_memory(Box::new(mock), &addresses()).unwrap();
    let rules = Rules {
        board: Some(Memory::Ddr4),
        kingston: true,
        hyperx: true,
        ..Rules::default()
    };
    let s = Session::new(rules, Arc::default(), 0);
    let detect = Port::new(&bus, Arc::clone(&s), Scope::Detect, &[0x58, 0x59, p::HYPERX]);
    for n in 0..2 {
        s.allow_kingston(n);
        assert!(detect.one(p::read_word(0x58 + n, 0x01)).is_err(), "nothing at the Kingston place");
    }
    s.allow_hyperx(&[0, 1]).unwrap();
    detect::hyperx_identity(&detect, &|| false).unwrap();
    s.verify(p::HYPERX, Chip::Hyperx { blocks: 0b0011 });
    assert!(s.verified(p::HYPERX));
    s
}

/// Section 14, question 44, and G19: what the gate lets through to the HyperX
/// chip once its identity passed, and everything it refuses.
#[test]
fn g19_the_gate_lets_the_hyperx_chip_have_only_its_frames_and_rainbow() {
    let s = hyperx_session();
    let me = Scope::Stick(p::HYPERX);
    let ok = |cmd: u8, value: u8| !refused(&s, me, &[write_byte(p::HYPERX, cmd, value)]);
    for (cmd, value) in [(0xE1, 0x01), (0xE1, 0x02), (0xE1, 0x03), (0xE5, 0x21), (0xE3, 0x05), (0xD1, 0x07), (0xD2, 0xD0)] {
        assert!(ok(cmd, value), "{cmd:02X} {value:02X}");
    }
    // The colours and brightness registers of blocks 0 and 1, the sticks present.
    for base in [0x11, 0x41] {
        for i in 0..15 {
            assert!(ok(base + i, 0xFF) && ok(base + i, 0), "{:02X}", base + i);
        }
        for i in 0..5 {
            assert!(ok(base + 0x10 + 3 * i, 100) && ok(base + 0x10 + 3 * i, 0));
            assert!(!ok(base + 0x10 + 3 * i, 101), "brightness over 100");
            assert!(!ok(base + 0x11 + 3 * i, 0), "not a brightness register");
        }
    }
    for (cmd, value) in [
        (0xE1, 0x00),
        (0xE1, 0x04),
        (0xE5, 0x00),
        (0xE5, 0x22),
        (0xE3, 0x00),
        (0xE3, 0x06),
        (0xD1, 0x00),
        (0xD2, 0x00),
        (0xD0, 0x00),
        (0x71, 0x00),
        (0x81, 0x64),
        (0xA1, 0x00),
        (0xB1, 0x64),
        (0x10, 0x00),
        (0x20, 0x00),
        (0x30, 0x00),
        (0x82, 0xF0),
        (0x01, 0xF0),
        (0x00, 0x00),
        (0xAA, 0x01),
    ] {
        assert!(!ok(cmd, value), "{cmd:02X} {value:02X}");
    }
    for op in every_write(p::HYPERX) {
        assert!(refused(&s, me, std::slice::from_ref(&op)), "{op:?}");
    }
    assert!(refused(&s, Scope::Detect, &[write_byte(p::HYPERX, 0xE1, 0x01)]), "nothing during the search");
    assert!(refused(&s, Scope::Stick(0x58), &[write_byte(p::HYPERX, 0xE1, 0x01)]));
    // Never anything at 0x27 on a DDR5 board, whatever the rules say.
    let ddr5 = Session::new(
        Rules {
            board: Some(Memory::Ddr5),
            kingston: true,
            hyperx: true,
            ..Rules::default()
        },
        Arc::default(),
        0,
    );
    assert!(ddr5.allow_hyperx(&[0]).is_err());
    for op in every_request(p::HYPERX) {
        assert!(refused(&ddr5, Scope::Detect, std::slice::from_ref(&op)) && refused(&ddr5, me, std::slice::from_ref(&op)), "{op:?}");
    }
}

/// Section 14, question 46, and 2.10: Crucial's sticks and a board device sit at
/// 0x20-0x23. Nothing ever goes there, whatever is on.
#[test]
fn nothing_ever_goes_to_0x20_0x23() {
    for addr in 0x20..=0x23 {
        assert!(!addresses().contains(&addr));
        for memory in [Memory::Ddr4, Memory::Ddr5] {
            let s = everything_on(memory);
            assert_all_refused(&s, &every_request(addr), "0x20-0x23");
            for op in every_request(addr) {
                assert!(refused(&s, Scope::Stick(addr), std::slice::from_ref(&op)), "{op:?}");
            }
            // The gate's own rule, with a chip as if identified there.
            s.sign(addr);
            s.verify(addr, Chip::EneDdr4 { generation: Generation::First, leds: 5 });
            for op in every_request(addr) {
                assert!(refused(&s, Scope::Stick(addr), std::slice::from_ref(&op)), "marked: {op:?}");
            }
        }
        // The memory bus's own rule, whoever sends.
        for op in every_request(addr) {
            assert!(crate::bus::memory_bus_refuses(&op).is_some(), "the bus: {op:?}");
        }
    }
    let mut rig = Rig::new();
    for addr in 0x20..=0x23 {
        rig.mock.attach(addr, ene("DIMM_LED-0102", 5));
    }
    rig.mock.attach(0x50, ddr4_spd());
    let all = settings(|s| {
        s.ene_ddr4 = true;
        s.ene_ddr4_move = true;
        s.xtreem = true;
        s.kingston = true;
    });
    rig.detect(&all, &board(Memory::Ddr4, &[Maker::GSkill]));
    rig.detect(&all, &board(Memory::Ddr4, &[Maker::Kingston]));
    assert!(rig.mock.log().iter().all(|op| !(0x20..=0x23).contains(&op.addr())));
}

/// Section 14, question 46: nothing at 0x27 or 0x77 on a board that names Crucial,
/// Micron or Patriot, or leaves a filled slot's maker empty. What it costs: an ENE
/// DDR5 stick at HID 7, when the kernel's files name it on such a board.
#[test]
fn nothing_goes_to_0x27_or_0x77_on_a_board_with_crucial_micron_patriot_or_a_nameless_slot() {
    let t = |sticks: &[(u8, &str, &str, [u8; 2])]| board_from(&smbios(sticks));
    let gskill = (0x1A, "G Skill Intl", "F4-3600C16-8GTZR", [0x04, 0xCD]);
    for (b, why) in [
        (t(&[gskill, (0x1A, "Crucial", "BL8G36C16U4BL.M8FE1", [0, 0])]), "Crucial or Micron"),
        (t(&[gskill, (0x1A, "Micron Technology", "X", [0, 0])]), "Crucial or Micron"),
        (t(&[gskill, (0x1A, "", "PVS416G400C9K", [0x85, 0x02])]), "Patriot"),
        (t(&[gskill, (0x1A, "Unknown", "X", [0, 0])]), "maker isn't named"),
        (t(&[gskill, (0x1A, "", "X", [0xFF, 0xFF])]), "maker isn't named"),
    ] {
        assert!(b.left_out().is_some_and(|w| w.contains(why)), "{b:?}");
        let f = detect::families(&settings(|s| {
            s.ene_ddr4 = true;
            s.ene_ddr4_move = true;
            s.kingston = true;
        }), &b, Memory::Ddr4);
        assert!(!f.power_on && !f.ene_move && !f.hyperx, "{f:?}");
    }
    assert_eq!(t(&[gskill, gskill]).left_out(), None);
    // The gate holds it, whatever else the rules allow.
    for memory in [Memory::Ddr4, Memory::Ddr5] {
        let rules = Rules {
            board: Some(memory),
            ene_ddr4: true,
            power_on: true,
            ene_move: true,
            kingston: true,
            hyperx: true,
            left_out: true,
            ..Rules::default()
        };
        let s = Session::new(rules, Arc::default(), 0);
        s.allow_ene_ddr5(7);
        assert!(s.allow_hyperx(&[0]).is_err());
        // The left-out rule alone, as if the HyperX test were open.
        s.open_hyperx();
        for addr in [p::HYPERX, p::POWER_ON] {
            for op in every_request(addr) {
                assert!(refused(&s, Scope::Detect, std::slice::from_ref(&op)), "{memory:?} {op:?}");
                assert!(refused(&s, Scope::Stick(addr), std::slice::from_ref(&op)), "{memory:?} {op:?}");
            }
        }
    }
    // ENE DDR5 at HID 7 (0x77) on such a board: left alone, with a note; HID 1 lit.
    let file = |spd, maker| Stick { memory: Some(Memory::Ddr5), by_id: maker, spd: Some(spd), ..Stick::default() };
    let ddr5 = |left_out: bool| Board {
        table: vec![
            table_stick(Memory::Ddr5, Maker::GSkill),
            table_stick(Memory::Ddr5, Maker::GSkill),
            Stick {
                by_text: Some(if left_out { Maker::Crucial } else { Maker::GSkill }),
                by_id: None,
                ..table_stick(Memory::Ddr5, Maker::GSkill)
            },
        ],
        files: vec![file(0x51, Some(Maker::GSkill)), file(0x57, Some(Maker::GSkill)), file(0x53, None)],
        unread: Vec::new(),
    };
    let on = settings(|s| s.ene_ddr5 = true);
    let mut rig = Rig::new();
    rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
    rig.mock.attach(0x77, ene("AUDA0-E6K5-0101", 8));
    let found = rig.detect(&on, &ddr5(true));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert!(rig.mock.log().iter().all(|op| op.addr() != 0x77 && op.addr() != 0x27));
    assert!(
        found.notes.iter().any(|n| n.contains("the G.Skill stick at 0x77 (HID 7) isn't looked for")),
        "{:?}",
        found.notes
    );
    let mut rig = Rig::new();
    rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
    rig.mock.attach(0x77, ene("AUDA0-E6K5-0101", 8));
    assert_eq!(rig.detect(&on, &ddr5(false)).devices.len(), 2, "kept on a board that names everyone");
}

/// Section 14, question 45, as the wave 3 reader answered it: Kingston's places
/// are read only where every filled slot is an unbuffered stick. The memory
/// table's widths, form factor and type detail decide, or where the kernel's SPD
/// files exist, byte 3 of each.
#[test]
fn kingston_is_read_only_where_every_stick_is_unbuffered() {
    let kind = |type_detail, total_width, data_width, form_factor| TableKind {
        total_width,
        data_width,
        form_factor,
        type_detail,
    };
    for k in [
        kind(0x4080, 64, 64, 0x09),
        kind(0x0080, 64, 64, 0x09),
        kind(0x0080, 32, 32, 0x09),
        kind(0x0080, 64, 64, 0x0D),
        kind(0x0080, 64, 64, 0x12),
        kind(0x0080, 64, 64, 0x13),
    ] {
        assert_eq!(k.not_unbuffered(), None, "{k:?}");
    }
    for (k, why) in [
        (kind(0x2080, 64, 64, 0x09), "type detail 0x2080"),
        (kind(0x8080, 64, 64, 0x09), "type detail 0x8080"),
        (kind(0xA080, 64, 64, 0x09), "type detail 0xA080"),
        (kind(0x1080, 64, 64, 0x09), "type detail 0x1080"),
        (kind(0x6080, 64, 64, 0x09), "type detail 0x6080"),
        (kind(0x0080, 72, 64, 0x09), "widths (72 bits in all, 64 of data)"),
        (kind(0x0080, 72, 72, 0x09), "widths (72 bits in all, 72 of data)"),
        (kind(0x0080, 80, 64, 0x09), "widths"),
        (kind(0x4080, 72, 64, 0x09), "widths"),
        (kind(0x0080, 0xFFFF, 0xFFFF, 0x09), "widths"),
        (kind(0x0080, 64, 64, 0x0F), "form factor 0x0F"),
        (kind(0x0080, 64, 64, 0x02), "form factor 0x02"),
        (kind(0x0080, 64, 64, 0x00), "form factor 0x00"),
    ] {
        let got = k.not_unbuffered();
        assert!(got.as_deref().is_some_and(|g| g.contains(why)), "{k:?}: {got:?}");
    }
    for (memory, byte3, ok) in [
        (Memory::Ddr4, 0x02, true),
        (Memory::Ddr4, 0x03, true),
        (Memory::Ddr4, 0x05, false),
        (Memory::Ddr4, 0x01, false),
        (Memory::Ddr4, 0x04, false),
        (Memory::Ddr4, 0x06, false),
        (Memory::Ddr5, 0x02, true),
        (Memory::Ddr5, 0x03, true),
        (Memory::Ddr5, 0x05, true),
        (Memory::Ddr5, 0x06, true),
        (Memory::Ddr5, 0x01, false),
        (Memory::Ddr5, 0x04, false),
        (Memory::Ddr5, 0x07, false),
    ] {
        assert_eq!(makers::spd_not_unbuffered(memory, byte3).is_none(), ok, "{memory:?} {byte3:02X}");
    }
    for high in [0x10, 0x20, 0x80, 0xF0] {
        for memory in [Memory::Ddr4, Memory::Ddr5] {
            let why = makers::spd_not_unbuffered(memory, high | 0x02).unwrap();
            assert!(why.contains("hybrid"), "{why}");
        }
    }
    // One registered stick in the memory table: no Kingston read anywhere, on
    // DDR5 (0x60 + HID) and on DDR4 (0x58 + slot), and the reason in a note.
    let on = settings(|s| s.kingston = true);
    for (memory, places) in [(Memory::Ddr5, 0x60..=0x67), (Memory::Ddr4, 0x58..=0x5F)] {
        let mut b = board(memory, &[Maker::Kingston; 2]);
        b.table[1].kind = Some(kind(0x2080, 72, 64, 0x09));
        let mut rig = Rig::new();
        rig.mock.attach(0x50, ddr4_spd());
        rig.mock.attach(0x51, hub(0));
        rig.mock.attach(p::HYPERX, hyperx());
        let found = rig.detect(&on, &b);
        assert!(found.devices.is_empty());
        assert!(
            rig.mock.log().iter().all(|op| !places.contains(&op.addr()) && op.addr() != p::HYPERX),
            "{memory:?}: {:?}",
            rig.log()
        );
        assert!(
            found.notes.iter().any(|n| n.contains("Kingston sticks aren't looked for")
                && n.contains("entry 2")
                && n.contains("registered")),
            "{:?}",
            found.notes
        );
    }
    // A table without a kind of stick: the same.
    let mut b = board(Memory::Ddr5, &[Maker::Kingston]);
    b.table[0].kind = None;
    assert!(b.kingston_places().is_err());
    // Where the kernel's files exist they decide the kind of stick, by each
    // file's byte 3, whatever the table says. One rule for both sources (fix
    // round, point 7; until then the files were read slot by slot): every filled
    // slot a Kingston stick, every one unbuffered, or nothing is read at all.
    let file = |spd, byte3| Stick {
        memory: Some(Memory::Ddr5),
        by_id: Some(Maker::Kingston),
        spd: Some(spd),
        module_type: Some(byte3),
        ..Stick::default()
    };
    let mut b = board(Memory::Ddr5, &[Maker::Kingston; 2]);
    for s in &mut b.table {
        s.kind = Some(kind(0x2080, 72, 64, 0x09));
    }
    b.files = vec![file(0x51, 0x02), file(0x53, 0x02)];
    let mut rig = Rig::new();
    rig.mock.attach(0x61, kingston(0x11));
    rig.mock.attach(0x63, kingston(0x11));
    let found = rig.detect(&on, &b);
    assert_eq!(found.devices.len(), 2, "{:?}", found.notes);
    // A registered stick (byte 3 0x01, an RDIMM) of any maker among them: nothing.
    let others = [
        Stick { by_id: Some(Maker::Kingston), ..file(0x53, 0x01) },
        Stick { by_id: Some(Maker::GSkill), ..file(0x53, 0x01) },
    ];
    for other in others {
        let mut b = board(Memory::Ddr5, &[Maker::Kingston; 2]);
        b.files = vec![file(0x51, 0x02), other.clone()];
        let mut rig = Rig::new();
        rig.mock.attach(0x61, kingston(0x11));
        rig.mock.attach(0x63, kingston(0x11));
        let found = rig.detect(&on, &b);
        assert!(found.devices.is_empty(), "{other:?}");
        assert!(rig.mock.log().iter().all(|op| !(0x60..=0x67).contains(&op.addr())), "{:?}", rig.log());
        assert!(
            found.notes.iter().any(|n| n.contains("Kingston sticks aren't looked for")),
            "{:?}",
            found.notes
        );
    }
    let mut b = board(Memory::Ddr5, &[Maker::Kingston; 2]);
    b.files = vec![file(0x51, 0x02), file(0x53, 0x01)];
    assert!(b.kingston_places().is_err_and(|why| why.contains("at 0x53") && why.contains("registered")));
    // One Kingston stick and one of another maker, both unbuffered: nothing.
    let mut b = board(Memory::Ddr5, &[Maker::Kingston, Maker::GSkill]);
    b.files = vec![file(0x51, 0x02), Stick { by_id: Some(Maker::GSkill), ..file(0x53, 0x02) }];
    let mut rig = Rig::new();
    rig.mock.attach(0x61, kingston(0x11));
    let found = rig.detect(&on, &b);
    assert!(found.devices.is_empty());
    assert!(rig.mock.log().iter().all(|op| !(0x60..=0x67).contains(&op.addr())), "{:?}", rig.log());
    assert_eq!(b.kingston_places(), Err("not every filled slot holds a stick that names Kingston alone".into()));
    // The same with the files alone, without a memory table.
    let b = Board {
        table: Vec::new(),
        files: vec![file(0x51, 0x02), Stick { by_id: Some(Maker::GSkill), ..file(0x53, 0x02) }],
        unread: Vec::new(),
    };
    assert!(b.kingston_places().is_err());
    // Byte 3 = 0x05: a CUDIMM on DDR5, read; a Mini-RDIMM on DDR4, not.
    let b = Board { table: Vec::new(), files: vec![file(0x51, 0x05)], unread: Vec::new() };
    assert!(b.kingston_places().is_ok());
    let b = Board {
        table: Vec::new(),
        files: vec![Stick { memory: Some(Memory::Ddr4), ..file(0x50, 0x05) }],
        unread: Vec::new(),
    };
    assert!(b.kingston_places().is_err_and(|why| why.contains("Mini") || why.contains("other than UDIMM")));
    // From the raw memory table: the widths, the form factor and the type detail.
    let mut raw = smbios(&[(0x22, "Kingston", "KF560C36BBEA-16", [0x01, 0x98])]);
    assert!(board_from(&raw).kingston_places().is_ok());
    raw[8 + 0x13] = 0x80;
    raw[8 + 0x14] = 0x20;
    let b = board_from(&raw);
    assert_eq!(makers::memory_devices(&raw)[0].kind.type_detail, 0x2080);
    assert!(b.kingston_places().is_err());
}

// ---------------------------------------------------------------------------
// The fix round after the two reviews (fix-memory-kingston-hyperx.md, points 1
// to 10)

/// The programs running, as a test changes them.
fn programs() -> (Arc<Mutex<Vec<String>>>, Running) {
    let list = Arc::new(Mutex::new(Vec::<String>::new()));
    let read = Arc::clone(&list);
    (list, Arc::new(move || read.lock().unwrap().clone()))
}

/// The driver's clock in a test: a sleep moves it on at once.
struct TestClock(Mutex<Instant>);

impl TestClock {
    fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new(Instant::now())))
    }

    fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }

    /// At least `at`: later when others came further meanwhile.
    fn reach(&self, at: Instant) {
        let mut now = self.0.lock().unwrap();
        *now = at.max(*now);
    }
}

impl kingston::Clock for TestClock {
    fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }

    fn sleep(&self, wait: Duration) {
        self.advance(wait);
    }
}

/// Kingston DDR5 sticks at 0x60 plus each HID (their hubs at 0x50 plus it), with
/// `kit` for their pace: found and started.
fn kingston_sticks(chips: &[(u8, SimKingston)], kit: kingston::Kit) -> (Rig, Vec<Box<dyn Device>>) {
    kingston_sticks_run(chips, kit, alone(), Duration::ZERO)
}

/// [`kingston_sticks`] with the programs `running`, each stick looking for them
/// once per `look_every`.
fn kingston_sticks_run(
    chips: &[(u8, SimKingston)],
    kit: kingston::Kit,
    running: Running,
    look_every: Duration,
) -> (Rig, Vec<Box<dyn Device>>) {
    let mut rig = Rig::new();
    rig.run.kit = kit;
    rig.run.look_every = look_every;
    for (hid, chip) in chips {
        rig.mock.attach(0x50 + hid, hub(0x00));
        rig.mock.attach(0x60 + hid, chip.clone());
    }
    let on = settings(|s| s.kingston = true);
    let b = board(Memory::Ddr5, &vec![Maker::Kingston; chips.len()]);
    let mut found = rig.detect_at(&on, &b, running, Instant::now());
    assert_eq!(found.devices.len(), chips.len(), "{:?}", found.notes);
    for dev in &mut found.devices {
        dev.start().unwrap();
    }
    rig.mock.take_log();
    (rig, found.devices)
}

/// Another program keeps the SMBus lock: for the first hold `first` says yes to,
/// and for the `more` holds after it.
fn busy_from(mock: &MockBus, first: impl Fn(&[Op]) -> bool + Send + Sync + 'static, more: u32) {
    let left: Mutex<Option<u32>> = Mutex::new(None);
    mock.set_lock_miss(move |ops| {
        let mut left = left.lock().unwrap();
        match *left {
            Some(0) => false,
            Some(n) => {
                *left = Some(n - 1);
                true
            }
            None if first(ops) => {
                *left = Some(more);
                true
            }
            None => false,
        }
    });
}

/// A hold of one write to `cmd`.
fn writes_to(cmd: u8) -> impl Fn(&[Op]) -> bool + Send + Sync + 'static {
    move |ops| matches!(ops, [Op::WriteByteData { cmd: c, .. }] if *c == cmd)
}

/// Kingston's five identity reads at `addr`.
fn kingston_identity_reads(addr: u8) -> Vec<String> {
    [0x01, 0x02, 0x03, 0x04, 0x06].iter().map(|c| format!("RW {addr:02X}: {c:02X}")).collect()
}

/// The end of a Kingston bracket fails `n` times, as a chip that doesn't
/// acknowledge it (`Io`), or as a bus that lost it (`Disconnected`).
fn end_fails(mock: &MockBus, n: u32, e: DeviceError) {
    let left = std::sync::atomic::AtomicU32::new(n);
    mock.set_hook(move |op| {
        let end = matches!(op, Op::WriteByteData { cmd: 0x08, value: 0x44, .. });
        let fail = end
            && left
                .fetch_update(std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst, |n| {
                    n.checked_sub(1)
                })
                .is_ok();
        fail.then(|| Err(e.clone()))
    });
}

/// Fix round, point 1 (section 12, question 43.5): once Kingston's program runs,
/// a lit Kingston stick gets nothing at all, not a hand-back, not an end it is
/// owed (the program's own end closes the bracket). Once the program is gone the
/// next take starts afresh: the identity, the first frame whole, and the start
/// values Candela kept for the hand-back.
#[test]
fn a_kingston_stick_gets_nothing_once_its_makers_program_runs() {
    for (memory, owed) in [(Memory::Ddr5, false), (Memory::Ddr4, false), (Memory::Ddr5, true), (Memory::Ddr4, true)] {
        let ddr5 = memory == Memory::Ddr5;
        let (addr, leds) = if ddr5 { (0x61, 12) } else { (0x5A, 10) };
        let chip = kingston(if ddr5 { 0x11 } else { 0x23 });
        let mut rig = Rig::new();
        if ddr5 {
            rig.mock.attach(0x51, hub(0x00));
        } else {
            rig.mock.attach(0x52, ddr4_spd());
        }
        rig.mock.attach(addr, chip.clone());
        let (list, running) = programs();
        let on = settings(|s| s.kingston = true);
        let mut found = rig.detect_at(&on, &board(memory, &[Maker::Kingston]), running, Instant::now());
        assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
        let dev = &mut found.devices[0];
        dev.start().unwrap();
        dev.write_frame(&vec![rgb(1, 1, 1); leds]).unwrap();
        if owed {
            // The next frame's end gets no answer: the kit owes it.
            end_fails(&rig.mock, 1, DeviceError::Disconnected);
            assert!(dev.write_frame(&vec![rgb(2, 2, 2); leds]).is_err());
            rig.mock.clear_hook();
        }
        rig.mock.take_log();
        list.lock().unwrap().push("furycontrollerservice.exe".into());
        let e = dev.keepalive().unwrap_err().to_string();
        assert!(e.contains("Kingston FURY CTRL"), "{e}");
        assert!(dev.write_frame(&vec![rgb(3, 3, 3); leds]).is_err());
        assert!(dev.keepalive().is_err());
        dev.stop().unwrap();
        assert!(dev.start().is_err());
        assert!(rig.mock.log().iter().all(|op| op.addr() != addr), "{memory:?} {owed}: {:?}", rig.log());
        // Gone: the identity again, no end, the first frame whole, the start
        // values at stop.
        list.lock().unwrap().clear();
        dev.start().unwrap();
        assert_eq!(rig.take_log(), kingston_identity_reads(addr), "{memory:?} {owed}");
        let frame = vec![rgb(4, 4, 4); leds];
        dev.write_frame(&frame).unwrap();
        assert_eq!(rig.take_log(), first_frame(addr, &rgbs(&frame)), "{memory:?} {owed}");
        dev.stop().unwrap();
        assert_eq!(rig.take_log(), bracket(addr, &[(0x09, 0x01), (0x20, 0x50)]), "{memory:?} {owed}");
    }
}

/// Fix round, point 1, for the HyperX chip: no rainbow and no closing pair once
/// Kingston's program runs; afresh once it is gone.
#[test]
fn the_hyperx_chip_gets_nothing_once_its_makers_program_runs() {
    for owed in [false, true] {
        let chip = hyperx();
        let (list, running) = programs();
        let (rig, mut found) = hyperx_rig_with(&chip, running);
        let dev = &mut found.devices[0];
        dev.start().unwrap();
        dev.write_frame(&[rgb(1, 1, 1); 10]).unwrap();
        if owed {
            // A frame that broke after its first write owes the closing pair.
            busy_from(&rig.mock, writes_to(0x11), 0);
            assert!(dev.write_frame(&[rgb(2, 2, 2); 10]).is_err());
            rig.mock.clear_lock_miss();
        }
        rig.mock.take_log();
        list.lock().unwrap().push("furycontrollerservice.exe".into());
        assert!(dev.keepalive().is_err());
        assert!(dev.write_frame(&[rgb(3, 3, 3); 10]).is_err());
        dev.stop().unwrap();
        assert!(dev.start().is_err());
        assert!(rig.mock.log().is_empty(), "{owed}: {:?}", rig.log());
        list.lock().unwrap().clear();
        dev.start().unwrap();
        let mut golden = lines(&["RB 27"]);
        golden.extend((0xA0..=0xAF).map(|c| format!("R 27: {c:02X}")));
        golden.extend(lines(&["W 27: E1 01", "W 27: E5 21", "W 27: E1 02", "W 27: E1 03"]));
        assert_eq!(rig.take_log(), golden, "{owed}");
        dev.write_frame(&[rgb(4, 4, 4); 10]).unwrap();
        assert_eq!(rig.take_log().len(), 10 * 5 + 2, "{owed}: every LED");
        dev.stop().unwrap();
        assert_eq!(
            rig.take_log(),
            lines(&["W 27: E1 01", "W 27: E3 05", "W 27: D1 07", "W 27: D2 D0", "W 27: E1 02", "W 27: E1 03"])
        );
    }
}

/// Fix round, point 1: a program seen only at the stop (the last look may be up
/// to LOOK_EVERY old) gets the sticks with nothing from Candela either: no
/// hand-back, no end owed, also for a stick given up with its one end owed.
#[test]
fn a_makers_program_seen_at_the_stop_gets_the_sticks_with_nothing_sent() {
    for given_up in [false, true] {
        let mut rig = Rig::new();
        rig.mock.attach(0x51, hub(0x00));
        let chip = kingston(0x11);
        rig.mock.attach(0x61, chip.clone());
        let (list, running) = programs();
        let on = settings(|s| s.kingston = true);
        let mut found = rig.detect_at(&on, &board(Memory::Ddr5, &[Maker::Kingston]), running, Instant::now());
        let dev = &mut found.devices[0];
        dev.start().unwrap();
        dev.write_frame(&[rgb(1, 1, 1); 12]).unwrap();
        if given_up {
            chip.fail_writes(0x50, 5);
            end_fails(&rig.mock, 5, DeviceError::Io("no acknowledge".into()));
            assert!(dev.write_frame(&[rgb(7, 0, 0); 12]).unwrap_err().to_string().contains("failed five times"));
            rig.mock.clear_hook();
        }
        rig.mock.take_log();
        list.lock().unwrap().push("furycontrollerservice.exe".into());
        dev.stop().unwrap();
        dev.stop().unwrap();
        assert!(rig.take_log().is_empty(), "{given_up}");
        assert!(dev.start().is_err());
        // Gone again: a stick that wasn't given up is taken afresh.
        list.lock().unwrap().clear();
        if !given_up {
            dev.start().unwrap();
            assert_eq!(rig.take_log(), kingston_identity_reads(0x61));
        }
    }
    let chip = hyperx();
    let (list, running) = programs();
    let (rig, mut found) = hyperx_rig_with(&chip, running);
    let dev = &mut found.devices[0];
    dev.start().unwrap();
    dev.write_frame(&[rgb(1, 1, 1); 10]).unwrap();
    busy_from(&rig.mock, writes_to(0x11), 0);
    assert!(dev.write_frame(&[rgb(2, 2, 2); 10]).is_err());
    rig.mock.clear_lock_miss();
    rig.mock.take_log();
    list.lock().unwrap().push("furycontrollerservice.exe".into());
    dev.stop().unwrap();
    assert!(rig.mock.log().is_empty(), "{:?}", rig.log());
}

/// Fix round, point 2: the bus tells a hold that never got the SMBus lock from a
/// transfer that failed; a real timeout stays a failure.
#[test]
fn the_bus_tells_a_missed_lock_from_a_failed_transfer() {
    let mock = MockBus::new("test memory SMBus");
    mock.attach(0x61, kingston(0x11));
    let bus = SharedBus::spawn_memory(Box::new(mock.clone()), &addresses()).unwrap();
    let write = vec![write_byte(0x61, 0x50, 1)];
    busy_from(&mock, |_| true, 0);
    assert!(matches!(bus.hold_unless_abandoned(write.clone()), Err(crate::bus::HoldError::LockMissed)));
    assert!(mock.log().is_empty(), "nothing went out");
    busy_from(&mock, |_| true, 0);
    assert!(matches!(bus.execute_all_unless_abandoned(write.clone()), Err(DeviceError::Timeout)));
    mock.clear_lock_miss();
    mock.set_hook(|_| Some(Err(DeviceError::Timeout)));
    assert!(matches!(
        bus.hold_unless_abandoned(write.clone()),
        Err(crate::bus::HoldError::Failed(DeviceError::Timeout))
    ));
    mock.clear_hook();
    bus.hold_unless_abandoned(write).unwrap();
}

/// Fix round, point 2: another program that keeps the SMBus lock five times in a
/// row doesn't make Candela give a Kingston stick up. The frame ends at the first
/// miss and its end is tried at once (second fix round, point 1); an end that
/// misses too is owed and is the first write at the next take, and the stick is
/// handed back at stop.
#[test]
fn a_busy_smbus_lock_is_not_a_kingston_stick_that_fails() {
    let chip = kingston(0x11);
    let (rig, mut dev) = kingston_rig(&chip);
    let mut frame = vec![rgb(0, 0, 0); 12];
    dev.write_frame(&frame).unwrap();
    rig.mock.take_log();
    busy_from(&rig.mock, writes_to(0x50), 4);
    frame[0] = rgb(7, 0, 0);
    assert!(matches!(dev.write_frame(&frame), Err(DeviceError::Timeout)));
    assert_eq!(rig.take_log(), lines(&["W 61: 08 53"]), "the colour write didn't go out, nor the end tried after it");
    // The next takes try the end first, and nothing else while the lock is kept.
    for _ in 0..3 {
        assert!(matches!(dev.write_frame(&frame), Err(DeviceError::Timeout)));
        assert!(rig.take_log().is_empty());
    }
    dev.write_frame(&frame).unwrap();
    let mut golden = lines(&["W 61: 08 44"]);
    golden.extend(first_frame(0x61, &rgbs(&frame)));
    assert_eq!(rig.take_log(), golden, "the end first, then the whole frame");
    dev.stop().unwrap();
    assert_eq!(rig.take_log(), bracket(0x61, &[(0x09, 0x01), (0x20, 0x50)]));
    // A miss on the colour write alone: the end goes right after it.
    let chip = kingston(0x11);
    let (rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    rig.mock.take_log();
    busy_from(&rig.mock, writes_to(0x50), 0);
    assert!(matches!(dev.write_frame(&[rgb(7, 0, 0); 12]), Err(DeviceError::Timeout)));
    assert_eq!(rig.take_log(), lines(&["W 61: 08 53", "W 61: 08 44"]));
    // The next take may be the stop: an end owed goes first there too.
    let chip = kingston(0x11);
    let (rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    busy_from(&rig.mock, writes_to(0x50), 1);
    assert!(dev.write_frame(&[rgb(7, 0, 0); 12]).is_err());
    rig.mock.take_log();
    dev.stop().unwrap();
    let mut golden = lines(&["W 61: 08 44"]);
    golden.extend(bracket(0x61, &[(0x09, 0x01), (0x20, 0x50)]));
    assert_eq!(rig.take_log(), golden);
    assert_eq!((chip.reg(0x09), chip.reg(0x08)), (0x01, 0x44));
}

/// Fix round, point 2: the same for a HyperX frame. The closing pair is owed once
/// a write of the frame went out, is tried at once (second fix round, point 1),
/// and when it misses too goes first at the next take.
#[test]
fn a_busy_smbus_lock_breaks_a_hyperx_frame_and_its_closing_pair_goes_first_next() {
    let chip = hyperx();
    let (rig, mut found) = hyperx_rig(&chip);
    let dev = &mut found.devices[0];
    dev.start().unwrap();
    let mut frame = vec![rgb(0, 0, 0); 10];
    dev.write_frame(&frame).unwrap();
    rig.mock.take_log();
    // From LED 0's red (block 0, 0x11) on, five holds miss the lock.
    busy_from(&rig.mock, writes_to(0x11), 4);
    frame[0] = rgb(9, 0, 0);
    assert!(matches!(dev.write_frame(&frame), Err(DeviceError::Timeout)));
    assert_eq!(rig.take_log(), lines(&["W 27: E1 01"]), "the red didn't go out, nor the pair tried after it");
    for _ in 0..3 {
        assert!(matches!(dev.write_frame(&frame), Err(DeviceError::Timeout)));
        assert!(rig.take_log().is_empty());
    }
    dev.write_frame(&frame).unwrap();
    let log = rig.take_log();
    assert_eq!(log[..2], lines(&["W 27: E1 02", "W 27: E1 03"]), "the closing pair first");
    assert_eq!(log.len(), 2 + 10 * 5 + 2, "then every LED again: {log:?}");
    assert_eq!(chip.reg(0x11), 9);
    // A miss on the red alone: the closing pair goes right after it.
    busy_from(&rig.mock, writes_to(0x11), 0);
    frame[0] = rgb(11, 0, 0);
    assert!(matches!(dev.write_frame(&frame), Err(DeviceError::Timeout)));
    assert_eq!(rig.take_log(), lines(&["W 27: E1 01", "W 27: E1 02", "W 27: E1 03"]));
    dev.write_frame(&frame).unwrap();
    rig.mock.take_log();
    // A miss at the frame's very first write sent nothing: nothing is owed.
    busy_from(&rig.mock, writes_to(0xE1), 0);
    frame[0] = rgb(10, 0, 0);
    assert!(matches!(dev.write_frame(&frame), Err(DeviceError::Timeout)));
    assert!(rig.take_log().is_empty());
    dev.write_frame(&frame).unwrap();
    let log = rig.take_log();
    assert_eq!(log[..2], lines(&["W 27: E1 01", "W 27: 11 0A"]), "no closing pair first: {log:?}");
    dev.stop().unwrap();
    assert_eq!(
        rig.take_log(),
        lines(&["W 27: E1 01", "W 27: E3 05", "W 27: D1 07", "W 27: D2 D0", "W 27: E1 02", "W 27: E1 03"])
    );
}

/// Fix round, point 2, and the second fix round, point 3: five real transfer
/// failures still give a Kingston stick up, and its one end is tried five times
/// in all. A chip that never acknowledges it had its five tries in the frame:
/// nothing at stop, and the bracket stays open. An end the bus lost goes at stop,
/// and nothing else, then or later.
#[test]
fn a_kingston_stick_given_up_still_gets_its_one_end() {
    for lost in [false, true] {
        let chip = kingston(0x11);
        let (rig, mut dev) = kingston_rig(&chip);
        dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
        rig.mock.take_log();
        chip.fail_writes(0x50, 5);
        if lost {
            end_fails(&rig.mock, 1, DeviceError::Disconnected);
        } else {
            end_fails(&rig.mock, 5, DeviceError::Io("no acknowledge".into()));
        }
        let err = dev.write_frame(&[rgb(7, 0, 0); 12]).unwrap_err();
        assert!(err.to_string().contains("failed five times"), "{err}");
        let mut golden = lines(&["W 61: 08 53"]);
        golden.extend(std::iter::repeat_n("W 61: 50 07".to_string(), 5));
        golden.extend(std::iter::repeat_n("W 61: 08 44".to_string(), if lost { 1 } else { 5 }));
        assert_eq!(rig.take_log(), golden, "{lost}");
        rig.mock.clear_hook();
        assert!(dev.write_frame(&[rgb(7, 0, 0); 12]).is_err());
        assert!(dev.start().is_err());
        assert!(rig.take_log().is_empty());
        dev.stop().unwrap();
        if lost {
            assert_eq!(rig.take_log(), lines(&["W 61: 08 44"]), "its one end, and no hand-back");
            assert_eq!(chip.reg(0x08), 0x44);
        } else {
            assert!(rig.take_log().is_empty(), "its end had its five tries");
            assert_eq!(chip.reg(0x08), 0x53, "the bracket stays open");
        }
        dev.stop().unwrap();
        assert!(rig.take_log().is_empty());
    }
}

/// Fix round, point 2: what a stick is owed is kept per address in the kit, so a
/// stick opened again (here after a new search) sends the end before any begin.
#[test]
fn a_kingston_stick_opened_again_sends_the_end_it_is_owed_first() {
    let chip = kingston(0x11);
    let (mut rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    // The colour write and the end tried after it miss the lock.
    busy_from(&rig.mock, writes_to(0x50), 1);
    assert!(dev.write_frame(&[rgb(7, 0, 0); 12]).is_err());
    rig.mock.clear_lock_miss();
    drop(dev);
    rig.mock.take_log();
    ask_new_search_on(&mut rig.run);
    let on = settings(|s| s.kingston = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::Kingston]));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    let dev = &mut found.devices[0];
    dev.start().unwrap();
    let frame = vec![rgb(5, 5, 5); 12];
    dev.write_frame(&frame).unwrap();
    let writes: Vec<String> = rig.take_log().into_iter().filter(|l| l.starts_with("W ")).collect();
    let mut golden = lines(&["W 61: 08 44"]);
    golden.extend(first_frame(0x61, &rgbs(&frame)));
    assert_eq!(writes, golden);
}

/// Fix round, point 3 (2.4.6): the effect handed back has one source, the start
/// value the gate keeps once the whole start read passed. Here the first take's
/// brightness read fails, and the stick shows another effect at the next take.
#[test]
fn the_effect_handed_back_is_the_one_read_with_the_whole_start_state() {
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    let chip = kingston(0x11);
    rig.mock.attach(0x61, chip.clone());
    let on = settings(|s| s.kingston = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::Kingston]));
    let dev = &mut found.devices[0];
    rig.mock.set_hook(|op| {
        matches!(op, Op::ReadWordData { cmd: 0x20, .. }).then(|| Err(DeviceError::Io("no answer".into())))
    });
    assert!(dev.start().is_err());
    rig.mock.clear_hook();
    chip.set(0x09, 0x02);
    dev.start().unwrap();
    dev.write_frame(&[rgb(1, 2, 3); 12]).unwrap();
    rig.mock.take_log();
    dev.stop().unwrap();
    assert_eq!(rig.take_log(), bracket(0x61, &[(0x09, 0x02), (0x20, 0x50)]));
    assert_eq!((chip.reg(0x09), chip.reg(0x20)), (0x02, 80));
}

/// Fix round, point 4: after an end without a reply the end may go again and
/// nothing else, until it went through or the epoch ends; a stick given up still
/// gets that one end, and nothing once it went.
#[test]
fn after_an_end_without_a_reply_only_the_end_may_follow() {
    for wake in [false, true] {
        let g = kingston_gate(Memory::Ddr5, 0x01);
        let (s, a) = (&g.session, g.addr);
        let me = Scope::Stick(a);
        let ok = |op: Op| !refused(s, me, &[op]);
        g.port.send(vec![write_byte(a, 0x08, 0x53)]).unwrap();
        assert!(!ok(write_byte(a, 0x08, 0x53)), "no begin inside a bracket");
        assert!(ok(write_byte(a, 0x50, 1)));
        end_fails(&g.mock, 1, DeviceError::Io("no acknowledge".into()));
        assert!(g.port.send(vec![write_byte(a, 0x08, 0x44)]).is_err());
        g.mock.clear_hook();
        for op in [
            write_byte(a, 0x50, 1),
            write_byte(a, 0x09, 0x10),
            write_byte(a, 0x20, 100),
            write_byte(a, 0x08, 0x53),
        ] {
            assert!(!ok(op.clone()), "{op:?}");
        }
        assert!(ok(write_byte(a, 0x08, 0x44)));
        if wake {
            // A new epoch: the identity again, then a bracket as at the start.
            g.epoch.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            assert!(!ok(write_byte(a, 0x08, 0x44)), "not identified in this epoch");
            s.sign_kingston(a, 0x11);
            s.verify(a, Chip::Kingston { ddr5: true, model: 0x11 });
        } else {
            g.port.send(vec![write_byte(a, 0x08, 0x44)]).unwrap();
        }
        assert!(ok(write_byte(a, 0x08, 0x53)) && ok(write_byte(a, 0x08, 0x44)), "{wake}");
        assert!(!ok(write_byte(a, 0x50, 1)), "{wake}: not inside a bracket");
    }
    // Given up (since the fourth fix round, point 4): the end alone, from its own
    // port, as long as the stick is identified in this epoch, whatever the gate
    // knows of its bracket (open, an end without a reply, none, or closed
    // again); every other request at its address refused, from every port; and
    // in a new epoch not even the end.
    for bracket in ["open", "end owed", "none"] {
        let g = kingston_gate(Memory::Ddr5, 0x01);
        let (s, a) = (&g.session, g.addr);
        let me = Scope::Stick(a);
        if bracket != "none" {
            g.port.send(vec![write_byte(a, 0x08, 0x53)]).unwrap();
        }
        if bracket == "end owed" {
            end_fails(&g.mock, 1, DeviceError::Io("no acknowledge".into()));
            assert!(g.port.send(vec![write_byte(a, 0x08, 0x44)]).is_err());
            g.mock.clear_hook();
        }
        s.shut(a);
        for n in 0..2 {
            assert!(!refused(s, me, &[write_byte(a, 0x08, 0x44)]), "{bracket} {n}");
            g.port.send(vec![write_byte(a, 0x08, 0x44)]).unwrap();
            assert_eq!(g.chip.reg(0x08), 0x44);
        }
        for scope in [me, Scope::Detect, Scope::Stick(a + 1)] {
            for cmd in 0..=u8::MAX {
                for value in 0..=u8::MAX {
                    let op = write_byte(a, cmd, value);
                    let end = (cmd, value) == (0x08, 0x44) && scope == me;
                    assert_eq!(refused(s, scope, std::slice::from_ref(&op)), !end, "{bracket} {scope:?} {op:?}");
                }
                assert!(refused(s, scope, &[p::read_word(a, cmd)]), "{bracket} {scope:?} {cmd:02X}");
            }
            for op in every_request(a) {
                assert!(refused(s, scope, std::slice::from_ref(&op)), "{bracket} {scope:?} {op:?}");
            }
        }
        g.epoch.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        assert!(refused(s, me, &[write_byte(a, 0x08, 0x44)]), "{bracket}: not identified in this epoch");
    }
}

/// Fix round, point 5 (7.3): every stick also waits a whole gap since the end of
/// its own last bracket, so one that joined a round late doesn't send again as
/// soon as the next round starts.
#[test]
fn every_kingston_stick_waits_a_whole_gap_since_its_own_last_bracket() {
    let gap = kingston::KIT_GAP;
    let ms = Duration::from_millis;
    let t = Instant::now();
    let mut round = kingston::Round::default();
    round.enter(0x61, t, gap);
    round.ended(0x61, t + ms(600));
    round.enter(0x63, t + ms(600), gap);
    round.ended(0x63, t + ms(1200));
    assert_eq!(round.wait_for(0x61, t + ms(1000), gap), Some(ms(600)), "its own gap ends at 1600 ms");
    round.enter(0x61, t + ms(1600), gap);
    round.ended(0x61, t + ms(1645));
    assert_eq!(round.wait_for(0x63, t + ms(1645), gap), Some(ms(555)), "not in this round, but its own gap");
    // The driver, by the mock's clock: two sticks, a whole frame each, then one
    // colour each.
    let clock = TestClock::new();
    let kit = kingston::Kit::with_clock(kingston::WAIT, gap, clock.clone());
    let (rig, mut devs) = kingston_sticks(&[(1, kingston(0x11)), (3, kingston(0x11))], kit);
    let times: Arc<Mutex<Vec<(String, Instant)>>> = Arc::default();
    {
        let (times, clock) = (Arc::clone(&times), Arc::clone(&clock));
        rig.mock.set_hook(move |op| {
            times.lock().unwrap().push((wire(op), clock.now()));
            None
        });
    }
    let mut frame = vec![rgb(0, 0, 0); 12];
    for dev in &mut devs {
        dev.write_frame(&frame).unwrap();
    }
    frame[0] = rgb(1, 0, 0);
    for dev in &mut devs {
        dev.write_frame(&frame).unwrap();
    }
    for addr in [0x61u8, 0x63] {
        let mine: Vec<(String, Instant)> = times
            .lock()
            .unwrap()
            .iter()
            .filter(|(l, _)| l.starts_with(&format!("W {addr:02X}: 08")))
            .cloned()
            .collect();
        assert_eq!(mine.len(), 4, "{mine:?}");
        let between = mine[2].1 - mine[1].1;
        assert!(between >= gap, "0x{addr:02X}: {between:?} from its end to its next begin");
    }
}

/// Fix round, point 5: four DDR5 sticks whose colours all differ from what they
/// showed are handed back within the time Candela has to stop, by the mock's
/// clock.
#[test]
fn the_kit_is_handed_back_within_the_time_candela_has_to_stop() {
    let clock = TestClock::new();
    let kit = kingston::Kit::with_clock(kingston::WAIT, kingston::KIT_GAP, clock.clone());
    let chips: Vec<(u8, SimKingston)> = (0..4)
        .map(|hid| {
            let chip = kingston(0x11);
            chip.set(0x09, 0x10);
            for reg in 0x50..=0x73 {
                chip.set(reg, reg);
            }
            (hid, chip)
        })
        .collect();
    let (rig, mut devs) = kingston_sticks(&chips, kit);
    for dev in &mut devs {
        dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    }
    // The lighting stood still for a while.
    clock.advance(Duration::from_secs(2));
    rig.mock.take_log();
    let stop = clock.now();
    for dev in &mut devs {
        dev.stop().unwrap();
    }
    let took = clock.now() - stop;
    assert!(took <= kingston::BACK_BUDGET, "{took:?}");
    let log = rig.take_log();
    for (hid, chip) in &chips {
        let a = 0x60 + hid;
        let mut regs: Vec<(u8, u8)> = (0x50..=0x73).map(|r| (r, r)).collect();
        regs.push((0x20, 0x50));
        let mine: Vec<String> = log.iter().filter(|l| l.starts_with(&format!("W {a:02X}:"))).cloned().collect();
        assert_eq!(mine, bracket(a, &regs), "0x{a:02X}");
        for reg in 0x50..=0x73 {
            assert_eq!(chip.reg(reg), reg);
        }
    }
}

/// Fix round, point 5: with every write tried again four times (300 ms of pauses
/// each) the sticks whose brackets still fit are handed back whole, the others
/// get nothing and keep Candela's colours, and no stick has a begin without its
/// end; a bracket that runs out of time mid-way ends at once, and that isn't an
/// error (second fix round, point 4: no try starts later than `LAST_TRY`).
#[test]
fn a_slow_hand_back_leaves_no_bracket_open() {
    let ddr5_kit = |clock: &Arc<TestClock>| {
        let clock: Arc<dyn kingston::Clock> = clock.clone();
        kingston::Kit::with_clock(kingston::WAIT, kingston::KIT_GAP, clock)
    };
    let retried = |mock: &MockBus| {
        let tries = std::sync::atomic::AtomicU32::new(0);
        mock.set_hook(move |op| {
            let fail = op.is_write() && tries.fetch_add(1, std::sync::atomic::Ordering::SeqCst) % 5 < 4;
            fail.then(|| Err(DeviceError::Io("no acknowledge".into())))
        });
    };
    // Begin, effect, brightness, end: 1.26 s per stick at this pace.
    let clock = TestClock::new();
    let chips: Vec<(u8, SimKingston)> = (0..4).map(|hid| (hid, kingston(0x11))).collect();
    let (rig, mut devs) = kingston_sticks(&chips, ddr5_kit(&clock));
    for dev in &mut devs {
        dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    }
    clock.advance(Duration::from_secs(2));
    rig.mock.take_log();
    retried(&rig.mock);
    let stop = clock.now();
    for dev in &mut devs {
        dev.stop().unwrap();
    }
    let took = clock.now() - stop;
    assert!(took <= kingston::BACK_BUDGET, "{took:?}");
    let log = rig.take_log();
    for (k, (hid, chip)) in chips.iter().enumerate() {
        let a = 0x60 + hid;
        if k < 2 {
            assert_eq!((chip.reg(0x09), chip.reg(0x20)), (0x01, 80), "0x{a:02X} handed back whole");
        } else {
            assert!(log.iter().all(|l| !l.starts_with(&format!("W {a:02X}"))), "0x{a:02X}: {log:?}");
            assert_eq!((chip.reg(0x09), chip.reg(0x20)), (0x10, 100), "0x{a:02X} keeps Candela's colours");
        }
        assert_eq!(chip.reg(0x08), 0x44, "0x{a:02X}: every begin got its end");
    }
    // One stick whose 39 writes take 12 s at this pace: the writes left when the
    // time runs out are left out, and the end goes at once.
    let clock = TestClock::new();
    let chip = kingston(0x11);
    chip.set(0x09, 0x10);
    for reg in 0x50..=0x73 {
        chip.set(reg, reg);
    }
    let (rig, mut devs) = kingston_sticks(&[(1, chip.clone())], ddr5_kit(&clock));
    devs[0].write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    clock.advance(Duration::from_secs(2));
    retried(&rig.mock);
    let stop = clock.now();
    devs[0].stop().unwrap();
    let took = clock.now() - stop;
    assert!(took <= kingston::LAST_TRY + kingston::WAIT, "{took:?}");
    assert_eq!(chip.reg(0x08), 0x44, "the bracket was ended");
}

/// Fix round, point 8 (2.10, section 11): on a DDR4 board that names Crucial,
/// Micron or Patriot or leaves a slot's maker empty, the ENE DDR4 and Xtreem
/// scans leave out 0x39-0x3C, where other programs move Crucial's sticks; a
/// board that names only G.Skill is scanned as before.
#[test]
fn nothing_goes_to_0x39_0x3c_on_a_board_with_crucial_micron_patriot_or_a_nameless_slot() {
    let on = settings(|s| {
        s.ene_ddr4 = true;
        s.xtreem = true;
    });
    let mut nameless = board(Memory::Ddr4, &[Maker::GSkill, Maker::GSkill]);
    nameless.table[1] = Stick { memory: Some(Memory::Ddr4), kind: Some(PLAIN_DIMM), ..Stick::default() };
    for b in [
        board(Memory::Ddr4, &[Maker::GSkill, Maker::Crucial]),
        board(Memory::Ddr4, &[Maker::GSkill, Maker::Patriot]),
        board(Memory::Ddr4, &[Maker::TeamGroup, Maker::Crucial]),
        nameless,
    ] {
        assert!(b.left_out().is_some(), "{b:?}");
        // The search's port forwards nothing there either.
        let f = detect::families(&on, &b, Memory::Ddr4);
        let list = detect::addresses(Memory::Ddr4, &f, true);
        assert!(list.iter().all(|a| !(0x39..=0x3C).contains(a)), "{b:?}: {list:02X?}");
        let mut rig = Rig::new();
        for addr in 0x39..=0x3C {
            rig.mock.attach(addr, ene("DIMM_LED-0102", 5));
        }
        rig.mock.attach(0x71, ene("DIMM_LED-0102", 5));
        let found = rig.detect(&on, &b);
        assert!(
            rig.mock.log().iter().all(|op| !(0x39..=0x3C).contains(&op.addr())),
            "{b:?}: {:?}",
            rig.log()
        );
        if !b.names(Maker::TeamGroup) {
            assert_eq!(found.devices.len(), 1, "0x71 is found as before: {:?}", found.notes);
        }
    }
    // The gate holds it too, whatever else the rules allow.
    for left_out in [false, true] {
        let rules = Rules { board: Some(Memory::Ddr4), ene_ddr4: true, xtreem: true, left_out, ..Rules::default() };
        let s = Session::new(rules, Arc::default(), 0);
        for addr in 0x39..=0x3C {
            assert_eq!(refused(&s, Scope::Detect, &[Op::ReadByte { addr }]), left_out, "0x{addr:02X}");
        }
    }
    // A board that names only G.Skill: 0x39-0x3C are scanned as before.
    let gskill = board(Memory::Ddr4, &[Maker::GSkill]);
    let list = detect::addresses(Memory::Ddr4, &detect::families(&on, &gskill, Memory::Ddr4), true);
    assert!((0x39..=0x3C).all(|a| list.contains(&a)), "{list:02X?}");
    let mut rig = Rig::new();
    rig.mock.attach(0x3A, ene("DIMM_LED-0102", 5));
    let found = rig.detect(&on, &gskill);
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    for addr in 0x39..=0x3C {
        assert!(rig.mock.log().iter().any(|op| op.addr() == addr), "0x{addr:02X}");
    }
}

/// Fix round, point 10: the gate's own rules for 0x20-0x23 and for the left-out
/// boards, each with every other mark there, so that the test fails when that
/// rule alone is taken out.
#[test]
fn the_gates_own_rules_hold_where_every_other_rule_would_let_a_request_through() {
    // 0x20-0x23: an ENE chip as if identified at each address.
    for memory in [Memory::Ddr4, Memory::Ddr5] {
        let s = everything_on(memory);
        for addr in 0x20..=0x23 {
            s.sign(addr);
            s.verify(addr, Chip::EneDdr4 { generation: Generation::First, leds: 5 });
            for op in every_request(addr) {
                assert!(refused(&s, Scope::Detect, std::slice::from_ref(&op)), "{memory:?} {op:?}");
                assert!(refused(&s, Scope::Stick(addr), std::slice::from_ref(&op)), "{memory:?} {op:?}");
            }
            for op in p::read_register(addr, 0x1000) {
                assert!(refused(&s, Scope::Detect, std::slice::from_ref(&op)), "{memory:?} {op:?}");
            }
            assert!(refused(&s, Scope::Detect, &p::read_register(addr, 0x1000)), "{memory:?} 0x{addr:02X}");
            assert!(refused(&s, Scope::Detect, &[Op::ReadByte { addr: 0x70 }, Op::ReadByte { addr }]));
        }
        // The same requests at an address of the list do go through.
        assert!(!refused(&s, Scope::Detect, &[Op::ReadByte { addr: 0x71 }]), "{memory:?}");
    }
    // Left out: 0x27 with its test open, 0x77 with every ENE maker's rule, and
    // 0x39-0x3C in the ENE DDR4 and Xtreem lists.
    for left_out in [false, true] {
        let rules = Rules {
            board: Some(Memory::Ddr4),
            ene_ddr4: true,
            power_on: true,
            xtreem: true,
            kingston: true,
            hyperx: true,
            left_out,
            ..Rules::default()
        };
        let s = Session::new(rules, Arc::default(), 0);
        s.open_hyperx();
        for addr in [p::HYPERX, p::POWER_ON, 0x39, 0x3A, 0x3B, 0x3C] {
            assert_eq!(refused(&s, Scope::Detect, &[Op::ReadByte { addr }]), left_out, "0x{addr:02X}");
        }
        assert!(!refused(&s, Scope::Detect, &[Op::ReadByte { addr: 0x3D }]), "0x3D stays in the list");
    }
}

/// Fix round, point 9: an identity test that reads wrong words takes the mark
/// back, so nothing more is written there.
#[test]
fn an_identity_test_that_reads_wrong_words_takes_the_mark_back() {
    let g = kingston_gate(Memory::Ddr5, 0x01);
    let a = g.addr;
    assert!(g.session.verified(a));
    assert!(!refused(&g.session, Scope::Stick(a), &[write_byte(a, 0x08, 0x53)]));
    g.chip.set(0x02, b'X');
    let kit = kingston::Kit::new(Duration::ZERO, Duration::ZERO);
    assert_eq!(kingston::identity(&g.port, a, &kit, &|| false), kingston::Identity::NotFury);
    g.session.verify(a, Chip::Kingston { ddr5: true, model: 0x11 });
    assert!(!g.session.verified(a));
    assert!(refused(&g.session, Scope::Stick(a), &[write_byte(a, 0x08, 0x53)]));
    // A forgotten stick (another program took it over) likewise.
    let g = kingston_gate(Memory::Ddr5, 0x01);
    g.session.forget(g.addr);
    assert!(!g.session.verified(g.addr));
    assert!(refused(&g.session, Scope::Stick(g.addr), &[write_byte(g.addr, 0x08, 0x53)]));
}

/// Fix round, point 9: a repeat search in the same boot reads Kingston's words
/// only where the sources allow it now, not wherever the memo says it found a
/// stick.
#[test]
fn a_repeat_search_reads_kingston_only_where_the_sources_allow_it_now() {
    let file = |spd| Stick {
        memory: Some(Memory::Ddr5),
        by_id: Some(Maker::Kingston),
        spd: Some(spd),
        module_type: Some(0x02),
        ..Stick::default()
    };
    let mut rig = Rig::new();
    rig.mock.attach(0x61, kingston(0x11));
    rig.mock.attach(0x63, kingston(0x11));
    let on = settings(|s| s.kingston = true);
    let found = rig.detect(&on, &Board { table: Vec::new(), files: vec![file(0x51), file(0x53)], unread: Vec::new() });
    assert_eq!(found.devices.len(), 2, "{:?}", found.notes);
    assert_eq!(rig.run.boot.memo.as_ref().unwrap().kingston, [1, 3]);
    rig.mock.take_log();
    // Later in the same boot the kernel's files name HID 1 alone.
    rig.run.new_search_asked = true;
    let found = rig.detect(&on, &Board { table: Vec::new(), files: vec![file(0x51)], unread: Vec::new() });
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert!(rig.mock.log().iter().all(|op| op.addr() != 0x63), "{:?}", rig.log());
    // And where they allow nothing now (another maker's stick): nothing at all.
    rig.mock.take_log();
    rig.run.new_search_asked = true;
    let other = Stick { by_id: Some(Maker::GSkill), ..file(0x53) };
    let found = rig.detect(&on, &Board { table: Vec::new(), files: vec![file(0x51), other], unread: Vec::new() });
    assert!(found.devices.is_empty());
    assert!(rig.mock.log().iter().all(|op| !(0x60..=0x67).contains(&op.addr())), "{:?}", rig.log());
}

// ---------------------------------------------------------------------------
// The second fix round (fix-memory-kingston-hyperx-2.md, points 1 to 10)

/// A HyperX chip as [`hyperx_rig`] finds it, with `kit` for the stop's times:
/// started.
fn hyperx_started(chip: &SimHyperx, kit: kingston::Kit) -> (Rig, Box<dyn Device>) {
    let mut rig = Rig::new();
    rig.run.kit = kit;
    rig.mock.attach(0x50, ddr4_spd());
    rig.mock.attach(0x52, ddr4_spd());
    rig.mock.attach(p::HYPERX, chip.clone());
    let on = settings(|s| s.kingston = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr4, &[Maker::Kingston; 2]));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    let mut dev = found.devices.remove(0);
    dev.start().unwrap();
    rig.mock.take_log();
    (rig, dev)
}

/// A kit on the mock's clock, at the real pace.
fn clocked_kit() -> (Arc<TestClock>, kingston::Kit) {
    let clock = TestClock::new();
    let kit = kingston::Kit::with_clock(kingston::WAIT, kingston::KIT_GAP, clock.clone());
    (clock, kit)
}

/// Every hold asked for from now on, with the mock clock's time; from the first
/// hold `first` says yes to on, another program keeps the SMBus lock for good.
fn lock_kept_from(
    mock: &MockBus,
    clock: &Arc<TestClock>,
    first: impl Fn(&[Op]) -> bool + Send + Sync + 'static,
) -> Arc<Mutex<Vec<(String, Instant)>>> {
    let holds: Arc<Mutex<Vec<(String, Instant)>>> = Arc::default();
    let (seen, clock) = (Arc::clone(&holds), Arc::clone(clock));
    let kept = std::sync::atomic::AtomicBool::new(false);
    mock.set_lock_miss(move |ops| {
        let what: Vec<String> = ops.iter().map(wire).collect();
        seen.lock().unwrap().push((what.join(" "), clock.now()));
        if first(ops) {
            kept.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        kept.load(std::sync::atomic::Ordering::SeqCst)
    });
    holds
}

/// A hold of the one write `cmd` = `value`.
fn writes(cmd: u8, value: u8) -> impl Fn(&[Op]) -> bool + Send + Sync + 'static {
    move |ops| matches!(ops, [Op::WriteByteData { cmd: c, value: v, .. }] if (*c, *v) == (cmd, value))
}

/// The HyperX chip's hand-back: its rainbow, then the closing pair.
fn hyperx_rainbow() -> Vec<String> {
    lines(&["W 27: E1 01", "W 27: E3 05", "W 27: D1 07", "W 27: D2 D0", "W 27: E1 02", "W 27: E1 03"])
}

/// HyperX's identity reads (7.4 step 1, G18).
fn hyperx_identity_reads() -> Vec<String> {
    let mut out = lines(&["RB 27"]);
    out.extend((0xA0..=0xAF).map(|c| format!("R 27: {c:02X}")));
    out
}

/// A Kingston DDR5 stick that showed another program's per-LED colours: its
/// hand-back writes them all.
fn kingston_lit_by_another() -> SimKingston {
    let chip = kingston(0x11);
    chip.set(0x09, 0x10);
    for reg in 0x50..=0x73 {
        chip.set(reg, reg);
    }
    chip
}

/// What [`kingston_lit_by_another`]'s hand-back writes after Candela's black.
fn its_own_colours() -> Vec<(u8, u8)> {
    let mut regs: Vec<(u8, u8)> = (0x50..=0x73).map(|r| (r, r)).collect();
    regs.push((0x20, 0x50));
    regs
}

/// Second fix round, point 1: at a stop a hold that missed the SMBus lock is
/// tried again (until the stop's time), not a return: the hand-back goes whole,
/// and its end is the last write. An end that misses the lock is tried again and
/// goes out.
#[test]
fn a_missed_lock_in_the_kingston_hand_back_is_tried_again_and_the_end_goes_last() {
    let chip = kingston_lit_by_another();
    let (rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    rig.mock.take_log();
    busy_from(&rig.mock, writes_to(0x55), 0);
    dev.stop().unwrap();
    let log = rig.take_log();
    assert_eq!(log.last().map(String::as_str), Some("W 61: 08 44"), "{log:?}");
    assert_eq!(log, bracket(0x61, &its_own_colours()));
    assert_eq!((chip.reg(0x55), chip.reg(0x20), chip.reg(0x08)), (0x55, 80, 0x44));
    // A miss on the hand-back's end.
    let chip = kingston_lit_by_another();
    let (rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    rig.mock.take_log();
    busy_from(&rig.mock, writes(0x08, 0x44), 1);
    dev.stop().unwrap();
    assert_eq!(rig.take_log(), bracket(0x61, &its_own_colours()));
    assert_eq!(chip.reg(0x08), 0x44);
}

/// Second fix round, point 1, for the HyperX chip: a missed lock on a rainbow
/// write or on the closing pair is tried again; the closing pair is the last
/// write.
#[test]
fn a_missed_lock_in_the_hyperx_hand_back_is_tried_again_and_the_closing_pair_goes_last() {
    for (cmd, value) in [(0xD1, 0x07), (0xE1, 0x02), (0xE1, 0x03)] {
        let chip = hyperx();
        let (rig, mut dev) = hyperx_started(&chip, kingston::Kit::new(Duration::ZERO, Duration::ZERO));
        dev.write_frame(&[rgb(1, 1, 1); 10]).unwrap();
        rig.mock.take_log();
        busy_from(&rig.mock, writes(cmd, value), 1);
        dev.stop().unwrap();
        assert_eq!(rig.take_log(), hyperx_rainbow(), "{cmd:02X} {value:02X}");
        assert_eq!(chip.reg(0xE1), 0x03);
    }
}

/// Second fix round, point 1: a stick that isn't taken but is owed an end (here
/// opened again by a new search, and the PC woke up since) gets that end at stop,
/// after this epoch's identity reads, and nothing else. A stick taken before the
/// PC woke up isn't handed back, but its owed end goes the same way.
#[test]
fn a_kingston_stick_not_taken_gets_its_owed_end_at_stop_after_its_identity() {
    let chip = kingston(0x11);
    let (mut rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    // The colour write and the end tried after it miss the lock.
    busy_from(&rig.mock, writes_to(0x50), 1);
    assert!(dev.write_frame(&[rgb(7, 0, 0); 12]).is_err());
    rig.mock.clear_lock_miss();
    drop(dev);
    ask_new_search_on(&mut rig.run);
    let on = settings(|s| s.kingston = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::Kingston]));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    rig.run.woke(Instant::now());
    rig.mock.take_log();
    found.devices[0].stop().unwrap();
    let mut golden = kingston_identity_reads(0x61);
    golden.push("W 61: 08 44".into());
    assert_eq!(rig.take_log(), golden);
    assert_eq!(chip.reg(0x08), 0x44);
    found.devices[0].stop().unwrap();
    assert!(rig.take_log().is_empty(), "nothing more");
    // Taken, then the PC woke up.
    let chip = kingston(0x11);
    let (mut rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    busy_from(&rig.mock, writes_to(0x50), 1);
    assert!(dev.write_frame(&[rgb(7, 0, 0); 12]).is_err());
    rig.mock.clear_lock_miss();
    rig.run.woke(Instant::now());
    rig.mock.take_log();
    dev.stop().unwrap();
    assert_eq!(rig.take_log(), golden, "no hand-back, the end after the identity");
}

/// Second fix round, points 1 and 4: another program keeps the SMBus lock from
/// the hand-back's first write after the begin on. The writes are tried until
/// 4 s after the stop call and the end until 4.5 s; no try starts later, `stop`
/// returns in time, and its error says the bracket may be open. The end stays
/// owed: once the lock is free, a later stop (the stick no longer taken, the PC
/// woken since) sends it after the identity reads.
#[test]
fn a_lock_never_got_at_the_kingston_stop_leaves_in_time_and_says_the_bracket_may_be_open() {
    let (clock, kit) = clocked_kit();
    let chip = kingston(0x11);
    let (mut rig, mut devs) = kingston_sticks(&[(1, chip.clone())], kit);
    devs[0].write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    clock.advance(Duration::from_secs(2));
    rig.mock.take_log();
    let holds = lock_kept_from(&rig.mock, &clock, writes_to(0x09));
    let stop = clock.now();
    let e = devs[0].stop().unwrap_err().to_string();
    let took = clock.now() - stop;
    assert!(e.contains("0x61") && e.contains("may be open"), "{e}");
    assert!(took <= kingston::LAST_TRY + kingston::LOCK_PAUSE, "{took:?}");
    let holds = holds.lock().unwrap().clone();
    assert!(holds.iter().all(|(_, at)| *at - stop <= kingston::LAST_TRY), "{holds:?}");
    let tried = |what: &str, from: Duration| holds.iter().filter(|(l, at)| l == what && *at - stop >= from).count();
    assert!(tried("W 61: 09 01", Duration::from_millis(3900)) > 0, "the effect until 4 s: {holds:?}");
    assert_eq!(tried("W 61: 20 50", Duration::ZERO), 0, "nothing after the write that never went: {holds:?}");
    assert!(tried("W 61: 08 44", Duration::from_millis(4400)) > 0, "the end until 4.5 s: {holds:?}");
    assert_eq!(rig.take_log(), lines(&["W 61: 08 53"]), "the begin alone went out");
    assert_eq!(chip.reg(0x08), 0x53);
    rig.mock.clear_lock_miss();
    clock.advance(kingston::STOP_WAIT);
    rig.run.woke(clock.now());
    devs[0].stop().unwrap();
    let mut golden = kingston_identity_reads(0x61);
    golden.push("W 61: 08 44".into());
    assert_eq!(rig.take_log(), golden);
    assert_eq!(chip.reg(0x08), 0x44);
}

/// Second fix round, points 1 and 4, for the HyperX chip: the lock kept from the
/// rainbow's second write on. The closing pair's first write is tried while its
/// second could still start before 4.5 s (fifth fix round, point 1), `stop`
/// returns in time and says the last frame may be open; a later stop sends the
/// pair after the identity reads.
#[test]
fn a_lock_never_got_at_the_hyperx_stop_leaves_in_time_and_says_the_frame_may_be_open() {
    let (clock, kit) = clocked_kit();
    let chip = hyperx();
    let (mut rig, mut dev) = hyperx_started(&chip, kit);
    dev.write_frame(&[rgb(1, 1, 1); 10]).unwrap();
    rig.mock.take_log();
    let holds = lock_kept_from(&rig.mock, &clock, writes_to(0xE3));
    let stop = clock.now();
    let e = dev.stop().unwrap_err().to_string();
    let took = clock.now() - stop;
    assert!(e.contains("closing pair") && e.contains("may be open"), "{e}");
    assert!(took <= kingston::LAST_TRY + kingston::LOCK_PAUSE, "{took:?}");
    let holds = holds.lock().unwrap().clone();
    assert!(holds.iter().all(|(_, at)| *at - stop <= kingston::LAST_TRY), "{holds:?}");
    let opens = kingston::LAST_TRY - kingston::HOLD - kingston::WAIT;
    let pair: Vec<Duration> = holds.iter().filter(|(l, _)| l == "W 27: E1 02").map(|(_, at)| *at - stop).collect();
    assert!(pair.iter().all(|at| *at < opens), "{pair:?}");
    assert!(pair.iter().any(|at| *at + kingston::LOCK_PAUSE >= opens), "the pair until then: {pair:?}");
    assert_eq!(rig.take_log(), lines(&["W 27: E1 01"]));
    rig.mock.clear_lock_miss();
    clock.advance(kingston::STOP_WAIT);
    rig.run.woke(clock.now());
    dev.stop().unwrap();
    let mut golden = hyperx_identity_reads();
    golden.extend(lines(&["W 27: E1 02", "W 27: E1 03"]));
    assert_eq!(rig.take_log(), golden);
}

/// Second fix round, point 2: an owed end is a bracket's end in a turn of its
/// own. It goes at once, the stick's gap counts from it, and the next begin waits
/// a whole gap after it.
#[test]
fn an_owed_end_takes_a_turn_of_its_own_and_the_next_begin_waits_a_whole_gap() {
    let (clock, kit) = clocked_kit();
    let (rig, mut devs) = kingston_sticks(&[(1, kingston(0x11))], kit);
    let mut frame = vec![rgb(0, 0, 0); 12];
    devs[0].write_frame(&frame).unwrap();
    busy_from(&rig.mock, writes_to(0x50), 1);
    frame[0] = rgb(1, 0, 0);
    assert!(devs[0].write_frame(&frame).is_err());
    rig.mock.clear_lock_miss();
    let called = clock.now();
    let times: Arc<Mutex<Vec<(String, Instant)>>> = Arc::default();
    {
        let (times, clock) = (Arc::clone(&times), Arc::clone(&clock));
        rig.mock.set_hook(move |op| {
            times.lock().unwrap().push((wire(op), clock.now()));
            None
        });
    }
    frame[0] = rgb(2, 0, 0);
    devs[0].write_frame(&frame).unwrap();
    let brackets: Vec<(String, Instant)> =
        times.lock().unwrap().iter().filter(|(l, _)| l.starts_with("W 61: 08")).cloned().collect();
    assert_eq!(brackets.len(), 3, "{brackets:?}");
    assert_eq!((brackets[0].0.as_str(), brackets[1].0.as_str()), ("W 61: 08 44", "W 61: 08 53"));
    assert_eq!(brackets[0].1, called, "the end at once");
    let between = brackets[1].1 - brackets[0].1;
    assert!(between >= kingston::KIT_GAP, "{between:?} from the owed end to the next begin");
}

/// Second fix round, point 3: the end a given-up stick is owed is tried five
/// times in all, however many stop calls come: here the bus loses every try, or
/// the frame's end missed the lock and the chip never acknowledges it.
#[test]
fn a_given_up_kingston_sticks_end_is_tried_five_times_in_all() {
    for lost in [true, false] {
        let chip = kingston(0x11);
        let (rig, mut dev) = kingston_rig(&chip);
        dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
        rig.mock.take_log();
        chip.fail_writes(0x50, 5);
        if lost {
            end_fails(&rig.mock, 100, DeviceError::Disconnected);
        } else {
            busy_from(&rig.mock, writes(0x08, 0x44), 0);
        }
        let e = dev.write_frame(&[rgb(7, 0, 0); 12]).unwrap_err().to_string();
        assert!(e.contains("failed five times") && e.contains("tried up to five times"), "{e}");
        if !lost {
            rig.mock.clear_lock_miss();
            end_fails(&rig.mock, 100, DeviceError::Io("no acknowledge".into()));
        }
        for _ in 0..8 {
            let _ = dev.stop();
        }
        let log = rig.take_log();
        let ends = log.iter().filter(|l| *l == "W 61: 08 44").count();
        assert_eq!(ends, 5, "{lost}: {log:?}");
        assert!(log.iter().all(|l| l == "W 61: 08 44" || l.starts_with("W 61: 50") || l == "W 61: 08 53"));
        assert_eq!(chip.reg(0x08), 0x53);
    }
}

/// Second fix round, point 4, as the third changed it (point 4): a pause's stop
/// round counts from its first stop call. Without a frame between, a stick
/// stopped 3.95 s after it no longer fits and keeps Candela's colours, also when
/// a stick was taken between; a frame of the kit that begins with no stop under
/// way ends the round, and the next stop call has 4 s of its own.
#[test]
fn a_pause_rounds_time_counts_from_its_first_call_until_a_frame_of_the_kit_begins() {
    for between in ["nothing", "a take", "a frame"] {
        let (clock, kit) = clocked_kit();
        let chips = [(1, kingston(0x11)), (3, kingston(0x11))];
        let (rig, mut devs) = kingston_sticks(&chips, kit);
        for dev in &mut devs {
            dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
        }
        clock.advance(Duration::from_secs(2));
        let first = clock.now();
        devs[0].stop().unwrap();
        if between != "nothing" {
            devs[0].start().unwrap();
        }
        if between == "a frame" {
            devs[0].write_frame(&[rgb(1, 1, 1); 12]).unwrap();
        }
        clock.advance(first + Duration::from_millis(3950) - clock.now());
        rig.mock.take_log();
        devs[1].stop().unwrap();
        let log = rig.take_log();
        if between == "a frame" {
            assert_eq!(log, bracket(0x63, &[(0x09, 0x01), (0x20, 0x50)]));
        } else {
            assert!(log.is_empty(), "{between}: {log:?}");
            assert_eq!(chips[1].1.reg(0x09), 0x10, "{between}: it keeps Candela's colours");
        }
    }
}

/// Second fix round, point 4: while a stop call of the kit is under way no stick
/// of the kit begins a frame; once none is, frames go on (a paused stick is
/// stopped alone, and the others keep their lighting).
#[test]
fn no_kingston_frame_begins_while_a_stick_of_the_kit_is_being_stopped() {
    let (clock, kit) = clocked_kit();
    let (rig, mut devs) = kingston_sticks(&[(1, kingston(0x11)), (3, kingston(0x11))], kit.clone());
    for dev in &mut devs {
        dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    }
    clock.advance(Duration::from_secs(2));
    rig.mock.take_log();
    {
        let _stopping = kit.stopping();
        let e = devs[1].write_frame(&[rgb(5, 5, 5); 12]).unwrap_err().to_string();
        assert!(e.contains("a stick of the kit is being stopped"), "{e}");
        assert!(rig.take_log().is_empty());
    }
    devs[1].write_frame(&[rgb(5, 5, 5); 12]).unwrap();
    assert_eq!(rig.take_log().first().map(String::as_str), Some("W 63: 08 53"));
}

/// Second fix round, point 4: no try starts later than 4.5 s after the stop
/// round's first call, but an end whose begin went out gets at least one: a stick
/// owed an end whose stop call comes 4.6 s after the first gets exactly that one
/// try, and no begin.
#[test]
fn a_late_stop_call_gives_an_owed_kingston_end_one_try_and_no_begin() {
    let (clock, kit) = clocked_kit();
    let (rig, mut devs) = kingston_sticks(&[(1, kingston(0x11)), (3, kingston(0x11))], kit);
    for dev in &mut devs {
        dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    }
    clock.advance(Duration::from_secs(2));
    busy_from(&rig.mock, writes_to(0x50), 1);
    assert!(devs[1].write_frame(&[rgb(1, 0, 0); 12]).is_err());
    rig.mock.clear_lock_miss();
    clock.advance(Duration::from_secs(2));
    let first = clock.now();
    devs[0].stop().unwrap();
    clock.advance(first + Duration::from_millis(4600) - clock.now());
    let holds = lock_kept_from(&rig.mock, &clock, |_| true);
    let e = devs[1].stop().unwrap_err().to_string();
    assert!(e.contains("0x63") && e.contains("may be open"), "{e}");
    let holds: Vec<String> = holds.lock().unwrap().iter().map(|(l, _)| l.clone()).collect();
    assert_eq!(holds, lines(&["W 63: 08 44"]));
    // With the lock free the end goes in its one try; the hand-back doesn't begin.
    rig.mock.clear_lock_miss();
    rig.mock.take_log();
    assert!(devs[1].stop().is_ok());
    assert_eq!(rig.take_log(), lines(&["W 63: 08 44"]));
}

/// Second fix round, point 5: one look for the whole kit. A lighting program that
/// one stick's look saw (here at its stop) stops every stick of the kit before
/// its next begin, without a look of its own; a look that finds none clears it.
#[test]
fn a_lighting_program_seen_by_one_kingston_stick_stops_every_stick_of_the_kit() {
    let (list, running) = programs();
    let (rig, mut devs) = kingston_sticks_run(
        &[(1, kingston(0x11)), (3, kingston(0x11))],
        kingston::Kit::new(Duration::ZERO, Duration::ZERO),
        running,
        Duration::from_secs(3600),
    );
    for dev in &mut devs {
        dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    }
    rig.mock.take_log();
    list.lock().unwrap().push("furycontrollerservice.exe".into());
    devs[0].stop().unwrap();
    let e = devs[1].write_frame(&[rgb(1, 0, 0); 12]).unwrap_err().to_string();
    assert!(e.contains("Kingston FURY CTRL"), "{e}");
    assert!(rig.take_log().is_empty(), "{:?}", rig.log());
    // Gone: the next start looks, finds none, and the stick is taken afresh.
    list.lock().unwrap().clear();
    devs[1].start().unwrap();
    devs[1].write_frame(&[rgb(1, 0, 0); 12]).unwrap();
    let log = rig.take_log();
    assert!(log.contains(&"W 63: 08 53".to_string()), "{log:?}");
}

/// Second fix round, point 7: where the kernel's SPD files are used there is one
/// readable file for every filled slot of the memory table. Three files for four
/// filled slots, or a file that can't be read: no Kingston stick is read, and the
/// note says why.
#[test]
fn kingston_sticks_are_read_only_with_a_readable_spd_file_for_every_filled_slot() {
    let file = |spd| Stick {
        memory: Some(Memory::Ddr5),
        by_id: Some(Maker::Kingston),
        spd: Some(spd),
        module_type: Some(0x02),
        ..Stick::default()
    };
    let on = settings(|s| s.kingston = true);
    let mut four = board(Memory::Ddr5, &[Maker::Kingston; 4]);
    four.files = vec![file(0x51), file(0x53), file(0x55), file(0x57)];
    assert!(four.kingston_places().is_ok());
    let mut three = four.clone();
    three.files.pop();
    let mut unread = three.clone();
    unread.unread = vec![0x57];
    let mut every_but_unread = four.clone();
    every_but_unread.unread = vec![0x57];
    for (b, why) in [
        (three, "the memory table lists 4 sticks and the kernel's SPD files 3"),
        (unread, "the kernel's SPD file at 0x57 couldn't be read"),
        (every_but_unread, "the kernel's SPD file at 0x57 couldn't be read"),
    ] {
        assert!(b.kingston_places().is_err_and(|e| e.contains(why)), "{why}");
        let mut rig = Rig::new();
        for hid in [1, 3, 5, 7] {
            rig.mock.attach(0x60 + hid, kingston(0x11));
        }
        let found = rig.detect(&on, &b);
        assert!(found.devices.is_empty(), "{why}");
        assert!(rig.mock.log().iter().all(|op| !(0x60..=0x67).contains(&op.addr())), "{why}: {:?}", rig.log());
        assert!(
            found.notes.iter().any(|n| n.contains("Kingston sticks aren't looked for") && n.contains(why)),
            "{why}: {:?}",
            found.notes
        );
    }
    // The same for the HyperX chip on DDR4: one file for two filled slots.
    let mut b = board(Memory::Ddr4, &[Maker::Kingston; 2]);
    b.files = vec![Stick { memory: Some(Memory::Ddr4), ..file(0x50) }];
    let mut rig = Rig::new();
    rig.mock.attach(p::HYPERX, hyperx());
    let found = rig.detect(&on, &b);
    assert!(found.devices.is_empty());
    assert!(rig.mock.log().iter().all(|op| op.addr() != p::HYPERX), "{:?}", rig.log());
}

/// Second fix round, point 8: the search says which makers' names left out
/// 0x39-0x3C; a board that names only G.Skill gets no such note.
#[test]
fn the_search_names_what_left_out_0x39_0x3c() {
    let on = settings(|s| {
        s.ene_ddr4 = true;
        s.xtreem = true;
    });
    let mut nameless = board(Memory::Ddr4, &[Maker::GSkill, Maker::GSkill]);
    nameless.table[1] = Stick { memory: Some(Memory::Ddr4), kind: Some(PLAIN_DIMM), ..Stick::default() };
    for (b, by) in [
        (board(Memory::Ddr4, &[Maker::GSkill, Maker::Crucial]), "a filled slot's maker is Crucial or Micron"),
        (board(Memory::Ddr4, &[Maker::GSkill, Maker::Patriot]), "a filled slot's maker is Patriot"),
        (nameless, "a filled slot's maker isn't named"),
    ] {
        let found = Rig::new().detect(&on, &b);
        assert!(
            found.notes.iter().any(|n| n.contains("0x39-0x3C, where other programs move Crucial's sticks")
                && n.contains(&format!("({by})"))),
            "{by}: {:?}",
            found.notes
        );
    }
    let found = Rig::new().detect(&on, &board(Memory::Ddr4, &[Maker::GSkill]));
    assert!(found.notes.iter().all(|n| !n.contains("0x39-0x3C")), "{:?}", found.notes);
}

/// Second fix round, point 10 (for point 8): the scan's own rule, with the gate's
/// and the port's list out of the way (both as on a board without the rule): no
/// read at 0x39-0x3C, while the same scan without the rule reads there.
#[test]
fn the_ddr4_scan_alone_leaves_out_0x39_0x3c() {
    let on = settings(|s| {
        s.ene_ddr4 = true;
        s.xtreem = true;
    });
    let b = board(Memory::Ddr4, &[Maker::GSkill, Maker::Crucial]);
    let f = detect::families(&on, &b, Memory::Ddr4);
    assert!(f.left_out);
    let open = detect::Families { left_out: false, ..f };
    for (families, reaches) in [(f, false), (open, true)] {
        let mock = MockBus::new("test memory SMBus");
        for addr in 0x39..=0x3C {
            mock.attach(addr, ene("DIMM_LED-0102", 5));
        }
        mock.attach(0x71, ene("DIMM_LED-0102", 5));
        let bus = SharedBus::spawn_memory(Box::new(mock.clone()), &addresses()).unwrap();
        let rules = Rules { board: Some(Memory::Ddr4), ene_ddr4: true, xtreem: true, ..Rules::default() };
        let epoch: Arc<AtomicU64> = Arc::default();
        let session = Session::new(rules, Arc::clone(&epoch), 0);
        let port = Port::new(&bus, session, Scope::Detect, &detect::addresses(Memory::Ddr4, &open, false));
        let (left_alone, kit) = (sticks::LeftAlone::default(), kingston::Kit::new(Duration::ZERO, Duration::ZERO));
        let ask = detect::Ask {
            settings: &on,
            board: &b,
            epoch,
            move_blocked: Some("a test".into()),
            known: None,
            asked: false,
            ddr5: None,
            keep: &|_| {},
            left_alone: &left_alone,
            kit: &kit,
            gap: Duration::ZERO,
        };
        let mut out = detect::Search::default();
        detect::ddr4_scan(&port, &ask, &families, &mut out);
        let there = mock.log().iter().any(|op| (0x39..=0x3C).contains(&op.addr()));
        assert_eq!(there, reaches, "{:?}", mock.log().iter().map(wire).collect::<Vec<_>>());
        assert!(out.sticks.iter().any(|s| s.addr == 0x71), "0x71 is found either way");
    }
}

/// Second fix round, point 10: a missed lock doesn't forget real failures. Two
/// failed tries of a hand-back's colour write, a missed lock (tried again at a
/// stop), then three more failed tries are five in a row without a reply: the
/// stick is given up, after its end. (Since the fourth fix round, point 4, an end
/// counts its own tries, so this no longer runs through the end:
/// [`a_kingston_end_after_four_failed_tries_of_a_write_still_gets_its_five`].)
#[test]
fn a_missed_lock_between_failures_still_gives_a_kingston_stick_up_after_five() {
    let chip = kingston_lit_by_another();
    let (rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    rig.mock.take_log();
    chip.fail_writes(0x50, 5);
    let colour = std::sync::atomic::AtomicU32::new(0);
    rig.mock.set_lock_miss(move |ops| {
        writes_to(0x50)(ops) && colour.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 2
    });
    let e = dev.stop().unwrap_err().to_string();
    assert!(e.contains("failed five times"), "{e}");
    let mut want = lines(&["W 61: 08 53"]);
    want.extend(lines(&["W 61: 50 50"; 5]));
    want.push("W 61: 08 44".into());
    assert_eq!(rig.take_log(), want);
}

/// Second fix round, point 10, through the gate itself (third fix round, point
/// 7): a HyperX take whose first write the gate refuses (the epoch moved on
/// during the identity's last read, so the identity doesn't count) sent nothing
/// and owes nothing, neither then nor at the next take.
#[test]
fn a_refused_first_hyperx_write_owes_no_closing_pair() {
    use std::sync::atomic::Ordering::{AcqRel, SeqCst};
    let chip = hyperx();
    let (rig, mut dev) = hyperx_started(&chip, kingston::Kit::new(Duration::ZERO, Duration::ZERO));
    let frame = vec![rgb(1, 1, 1); 10];
    dev.write_frame(&frame).unwrap();
    // The bus's state became unknown: the next frame tests the identity again.
    rig.run.epoch.fetch_add(1, AcqRel);
    rig.mock.take_log();
    let (epoch, once) = (Arc::clone(&rig.run.epoch), std::sync::atomic::AtomicBool::new(true));
    rig.mock.set_hook(move |op| {
        if matches!(op, Op::ReadByteData { cmd: 0xAF, .. }) && once.swap(false, SeqCst) {
            epoch.fetch_add(1, AcqRel);
        }
        None
    });
    let e = dev.write_frame(&frame).unwrap_err().to_string();
    assert!(e.contains("the HyperX chip's identity hasn't passed in this session"), "{e}");
    assert_eq!(rig.take_log(), hyperx_identity_reads(), "nothing written, so no closing pair after it");
    assert!(rig.run.kit.owed.get(p::HYPERX).is_empty());
    dev.write_frame(&frame).unwrap();
    let log = rig.take_log();
    let after = &log[hyperx_identity_reads().len()..];
    assert_eq!(after[..2], lines(&["W 27: E1 01", "W 27: E5 21"]), "no closing pair first: {log:?}");
}

// ---------------------------------------------------------------------------
// The third fix round (fix-memory-kingston-hyperx-3.md, points 1 to 7)

/// The first begin at a Kingston stick fails (sent, no reply); from then on
/// another program keeps the SMBus lock for every hold `kept` says yes to.
fn begin_fails_then(mock: &MockBus, kept: impl Fn(&[Op]) -> bool + Send + Sync + 'static) {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let failed = Arc::new(AtomicBool::new(false));
    let fail = Arc::clone(&failed);
    mock.set_hook(move |op| {
        let begin = matches!(op, Op::WriteByteData { cmd: 0x08, value: 0x53, .. });
        (begin && !fail.swap(true, SeqCst)).then(|| Err(DeviceError::Io("no acknowledge".into())))
    });
    mock.set_lock_miss(move |ops| failed.load(SeqCst) && kept(ops));
}

/// [`lock_kept_from`], where each hold that misses the lock takes PawnIO's whole
/// wait for the SMBus mutex on the mock's clock, as on Windows.
fn lock_kept_costly(
    mock: &MockBus,
    clock: &Arc<TestClock>,
    first: impl Fn(&[Op]) -> bool + Send + Sync + 'static,
) -> Arc<Mutex<Vec<(String, Instant)>>> {
    let holds: Arc<Mutex<Vec<(String, Instant)>>> = Arc::default();
    let (seen, clock) = (Arc::clone(&holds), Arc::clone(clock));
    let kept = std::sync::atomic::AtomicBool::new(false);
    mock.set_lock_miss(move |ops| {
        let what: Vec<String> = ops.iter().map(wire).collect();
        seen.lock().unwrap().push((what.join(" "), clock.now()));
        if first(ops) {
            kept.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        let miss = kept.load(std::sync::atomic::Ordering::SeqCst);
        if miss {
            clock.advance(crate::sysmutex::LOCK_TIMEOUT);
        }
        miss
    });
    holds
}

/// When the holds of `what` began.
fn holds_of(holds: &Mutex<Vec<(String, Instant)>>, what: &str) -> Vec<Instant> {
    holds.lock().unwrap().iter().filter(|(w, _)| w == what).map(|(_, at)| *at).collect()
}

/// Third fix round, point 1: a hand-back begin that failed once (it may have
/// reached the chip) and then missed the SMBus lock until its bracket no longer
/// fit still gets its end: the end goes out once the lock comes; when it never
/// does, the end stays owed and the stop says the bracket may be open.
#[test]
fn a_kingston_begin_that_failed_once_then_missed_the_lock_gets_its_end_at_a_stop() {
    for lock_comes in [true, false] {
        let (clock, kit) = clocked_kit();
        let chip = kingston_lit_by_another();
        let (rig, mut devs) = kingston_sticks(&[(1, chip.clone())], kit);
        devs[0].write_frame(&[rgb(0, 0, 0); 12]).unwrap();
        clock.advance(Duration::from_secs(2));
        rig.mock.take_log();
        if lock_comes {
            begin_fails_then(&rig.mock, writes(0x08, 0x53));
        } else {
            begin_fails_then(&rig.mock, |_| true);
        }
        let stopped = devs[0].stop();
        let log = rig.take_log();
        if lock_comes {
            stopped.unwrap();
            assert_eq!(log, lines(&["W 61: 08 53", "W 61: 08 44"]));
            assert_eq!(chip.reg(0x08), 0x44);
            assert!(rig.run.kit.owed.get(0x61).is_empty());
        } else {
            let e = stopped.unwrap_err().to_string();
            assert!(e.contains("the end of the bracket at 0x61 didn't go out") && e.contains("may be open"), "{e}");
            assert_eq!(log, lines(&["W 61: 08 53"]));
            assert!(!rig.run.kit.owed.get(0x61).is_empty());
        }
    }
}

/// Third fix round, point 1, in a frame: a begin that failed once and then
/// missed the lock gets its end at once; when that misses the lock too, the end
/// is owed and goes out at the stop, also when the hand-back has nothing to
/// write (here: its own effect can lock the stick, and its brightness is out of
/// range).
#[test]
fn a_kingston_frames_begin_that_failed_once_then_missed_the_lock_gets_its_end() {
    for end_goes in [true, false] {
        let chip = kingston(0x11);
        chip.set(0x09, 0x03);
        chip.set(0x20, 0xFF);
        let (rig, mut dev) = kingston_rig(&chip);
        if end_goes {
            begin_fails_then(&rig.mock, writes(0x08, 0x53));
        } else {
            begin_fails_then(&rig.mock, |_| true);
        }
        assert!(dev.write_frame(&[rgb(1, 2, 3); 12]).is_err());
        let log = rig.take_log();
        rig.mock.clear_lock_miss();
        rig.mock.clear_hook();
        if end_goes {
            assert_eq!(log, lines(&["W 61: 08 53", "W 61: 08 44"]), "{end_goes}");
            assert!(rig.run.kit.owed.get(0x61).is_empty());
        } else {
            assert_eq!(log, lines(&["W 61: 08 53"]), "{end_goes}");
            dev.stop().unwrap();
            assert_eq!(rig.take_log(), lines(&["W 61: 08 44"]), "the owed end at the stop");
            assert_eq!(chip.reg(0x08), 0x44);
        }
    }
}

/// Third fix round, point 2a: once the service began its stop, a Kingston frame
/// under way ends at the next write, with its end at once, and no frame begins
/// after it; the stop still hands the stick back.
#[test]
fn the_services_stop_ends_a_kingston_frame_under_way_with_its_end_and_no_frame_begins_after_it() {
    let chip = kingston(0x11);
    let (rig, mut dev) = kingston_rig(&chip);
    let ending = rig.run.kit.ending.clone();
    rig.mock.set_hook(move |op| {
        if matches!(op, Op::WriteByteData { cmd: 0x50, .. }) {
            ending.set(Instant::now());
        }
        None
    });
    let e = dev.write_frame(&[rgb(1, 2, 3); 12]).unwrap_err().to_string();
    assert!(e.contains("Candela is stopping"), "{e}");
    let log = rig.take_log();
    assert_eq!(log[..3], lines(&["W 61: 08 53", "W 61: 09 10", "W 61: 20 64"]), "{log:?}");
    assert!(log.len() == 5 && log[3].starts_with("W 61: 50 ") && log[4] == "W 61: 08 44", "{log:?}");
    assert_eq!(chip.reg(0x08), 0x44);
    let e = dev.write_frame(&[rgb(4, 5, 6); 12]).unwrap_err().to_string();
    assert!(e.contains("Candela is stopping"), "{e}");
    assert!(rig.take_log().is_empty(), "no frame begins");
    dev.stop().unwrap();
    assert_eq!(rig.take_log(), bracket(0x61, &[(0x09, 0x01), (0x20, 0x50)]), "the hand-back");
}

/// Third fix round, points 2a and 5, HyperX: the service's stop, and a lighting
/// program seen part way, leave the rest of a frame out and send the closing
/// pair at once; after the stop no frame begins, after the program nothing goes.
#[test]
fn a_hyperx_frame_cut_short_sends_its_closing_pair_at_once_and_nothing_after_it() {
    for mark in ["the service's stop", "a lighting program"] {
        let chip = hyperx();
        let (rig, mut dev) = hyperx_started(&chip, kingston::Kit::new(Duration::ZERO, Duration::ZERO));
        let mut frame = vec![rgb(1, 1, 1); 10];
        dev.write_frame(&frame).unwrap();
        rig.mock.take_log();
        let kit = rig.run.kit.clone();
        let seen = mark == "a lighting program";
        rig.mock.set_hook(move |op| {
            if matches!(op, Op::WriteByteData { cmd: 0x11, .. }) {
                if seen {
                    kit.seen.looked(&["OpenRGB"]);
                } else {
                    kit.ending.set(Instant::now());
                }
            }
            None
        });
        frame[0] = rgb(2, 0, 0);
        frame[1] = rgb(2, 0, 0);
        let e = dev.write_frame(&frame).unwrap_err().to_string();
        let why = if seen { "OpenRGB is running" } else { "Candela is stopping" };
        assert!(e.contains(why), "{mark}: {e}");
        assert_eq!(rig.take_log(), lines(&["W 27: E1 01", "W 27: 11 02", "W 27: E1 02", "W 27: E1 03"]), "{mark}");
        assert!(rig.run.kit.owed.get(p::HYPERX).is_empty(), "{mark}");
        frame[2] = rgb(3, 0, 0);
        assert!(dev.write_frame(&frame).is_err(), "{mark}");
        assert!(rig.take_log().is_empty(), "{mark}: nothing after it");
    }
}

/// Third fix round, point 2b: the identity reads of a stick not identified in
/// this epoch count in the stop's time, for a pause from its stop call on and
/// at the service's stop from its moment: reads that use up the 4 s leave no
/// time for the hand-back, and no begin goes.
#[test]
fn a_kingston_sticks_identity_reads_count_in_the_stops_time() {
    for service in [false, true] {
        let (clock, kit) = clocked_kit();
        let chip = kingston(0x11);
        let (rig, mut devs) = kingston_sticks(&[(1, chip.clone())], kit.clone());
        devs[0].write_frame(&[rgb(0, 0, 0); 12]).unwrap();
        clock.advance(Duration::from_secs(2));
        if service {
            kit.ending.set(clock.now());
        }
        rig.run.session.upgrade().unwrap().forget(0x61);
        rig.mock.take_log();
        let slow = Arc::clone(&clock);
        rig.mock.set_hook(move |op| {
            if matches!(op, Op::ReadWordData { addr: 0x61, .. }) {
                slow.advance(Duration::from_millis(800));
            }
            None
        });
        devs[0].stop().unwrap();
        assert_eq!(rig.take_log(), kingston_identity_reads(0x61), "service {service}: no begin");
        assert_eq!(chip.reg(0x09), 0x10, "service {service}: it keeps Candela's colours");
    }
}

/// Third fix round, point 2c, and the reviewer's untested path: a hand-back
/// begin that misses the SMBus lock is tried again only while its whole bracket
/// still fits before the 4 s (by the pace measured last), then left out with one
/// log line: nothing went out, nothing is owed.
#[test]
fn a_kingston_hand_back_begin_is_tried_again_only_while_its_bracket_fits() {
    let (clock, kit) = clocked_kit();
    let chip = kingston_lit_by_another();
    let (rig, mut devs) = kingston_sticks(&[(1, chip.clone())], kit.clone());
    devs[0].write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    clock.advance(Duration::from_secs(2));
    rig.mock.take_log();
    let holds = lock_kept_from(&rig.mock, &clock, writes(0x08, 0x53));
    let first = clock.now();
    let need = kit.need(its_own_colours().len() + 2);
    devs[0].stop().unwrap();
    assert!(rig.take_log().is_empty());
    assert!(rig.run.kit.owed.get(0x61).is_empty(), "nothing owed");
    let tries = holds_of(&holds, "W 61: 08 53");
    let last = *tries.last().unwrap();
    let back = first + kingston::BACK_BUDGET;
    assert!(tries.len() > 1 && last + need <= back, "{} tries, the last {:?} before the 4 s", tries.len(), back - last);
    assert!(last + need + kingston::LOCK_PAUSE * 2 > back, "tried again until then: {:?}", back - last);
    assert_eq!(chip.reg(0x09), 0x10, "it keeps Candela's colours");
}

/// Third fix round, point 2d: counted from the service's moment, the last try of
/// an end starts by 4.5 s and is over, PawnIO's whole wait for the lock
/// included, before the service's 5 s are; also for a stop call that comes late.
#[test]
fn the_last_try_of_a_kingston_end_is_over_inside_the_services_wait() {
    let (clock, kit) = clocked_kit();
    let chip = kingston_lit_by_another();
    let (rig, mut devs) = kingston_sticks(&[(1, chip.clone())], kit.clone());
    devs[0].write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    clock.advance(Duration::from_secs(2));
    let moment = clock.now();
    kit.ending.set(moment);
    // The worker finishes its frame first.
    clock.advance(Duration::from_millis(600));
    rig.mock.take_log();
    let holds = lock_kept_costly(&rig.mock, &clock, writes(0x08, 0x44));
    let e = devs[0].stop().unwrap_err().to_string();
    assert!(e.contains("may be open"), "{e}");
    let ends = holds_of(&holds, "W 61: 08 44");
    let last = *ends.last().unwrap();
    assert!(ends.len() > 3, "tried again: {ends:?}");
    assert!(last < moment + kingston::LAST_TRY, "{:?}", last - moment);
    assert!(last + crate::sysmutex::LOCK_TIMEOUT < moment + kingston::STOP_WAIT, "{:?}", last - moment);
    assert!(holds.lock().unwrap().iter().all(|(_, at)| *at < moment + kingston::LAST_TRY), "no hold starts later");
}

/// The reviewer's untested path: a stop call while a frame waits for its turn
/// starts a pause's stop round; the frame, asked for before the round began, is
/// refused even once that call is over. One asked for after it goes, and ends
/// the round.
#[test]
fn a_frame_that_began_waiting_before_a_pauses_stop_round_is_refused() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    struct StopWhileWaiting {
        clock: Arc<TestClock>,
        kit: std::sync::OnceLock<kingston::Kit>,
        armed: AtomicBool,
    }
    impl Clock for StopWhileWaiting {
        fn now(&self) -> Instant {
            self.clock.now()
        }
        fn sleep(&self, wait: Duration) {
            self.clock.advance(wait);
            if self.armed.swap(false, SeqCst)
                && let Some(kit) = self.kit.get()
            {
                drop(kit.stopping());
            }
        }
    }
    let clock = Arc::new(StopWhileWaiting {
        clock: TestClock::new(),
        kit: std::sync::OnceLock::new(),
        armed: AtomicBool::new(false),
    });
    let kit = kingston::Kit::with_clock(kingston::WAIT, kingston::KIT_GAP, clock.clone());
    assert!(clock.kit.set(kit.clone()).is_ok());
    drop(kit.frame(0x61).unwrap());
    clock.armed.store(true, SeqCst);
    assert_eq!(kit.frame(0x61).err(), Some(kingston::STICK_STOPS));
    assert!(kit.frame(0x61).is_ok());
    let stopping = kit.stopping();
    let fresh = clock.now() + kingston::BACK_BUDGET;
    assert_eq!(stopping.times.back, fresh, "that frame ended the round");
}

/// The reviewer's untested path: the HyperX hand-back's first write missing the
/// SMBus lock until the 4 s are up: tried again until then, then left out with
/// one log line; nothing went out and nothing is owed, so the next take sends
/// no closing pair first.
#[test]
fn a_hyperx_hand_back_whose_first_write_misses_the_lock_until_the_time_is_up_owes_nothing() {
    let (clock, kit) = clocked_kit();
    let chip = hyperx();
    let (rig, mut dev) = hyperx_started(&chip, kit);
    dev.write_frame(&[rgb(1, 1, 1); 10]).unwrap();
    rig.mock.take_log();
    let holds = lock_kept_from(&rig.mock, &clock, writes(0xE1, 0x01));
    let first = clock.now();
    dev.stop().unwrap();
    assert!(rig.take_log().is_empty());
    assert!(rig.run.kit.owed.get(p::HYPERX).is_empty());
    let tries = holds_of(&holds, "W 27: E1 01");
    let last = *tries.last().unwrap();
    // Since the fourth fix round, point 1: one hold earlier than Kingston's.
    let back = first + kingston::BACK_BUDGET - kingston::HOLD;
    assert!(tries.len() > 1 && last < back && last + kingston::LOCK_PAUSE * 2 > back, "{:?}", back - last);
    rig.mock.clear_lock_miss();
    dev.start().unwrap();
    assert_eq!(rig.take_log()[..2], lines(&["W 27: E1 01", "W 27: E5 21"]), "no closing pair first");
}

/// Third fix round, point 4: a pause's stop round takes nothing from the
/// service's stop, which counts from its own moment: a stick stopped 3.95 s
/// after another was paused still gets its whole hand-back.
#[test]
fn a_pause_shortly_before_the_services_stop_takes_nothing_from_its_time() {
    let (clock, kit) = clocked_kit();
    let chips = [(1, kingston(0x11)), (3, kingston(0x11))];
    let (rig, mut devs) = kingston_sticks(&chips, kit.clone());
    for dev in &mut devs {
        dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    }
    clock.advance(Duration::from_secs(2));
    devs[0].stop().unwrap();
    clock.advance(Duration::from_millis(3950));
    kit.ending.set(clock.now());
    rig.mock.take_log();
    devs[1].stop().unwrap();
    assert_eq!(rig.take_log(), bracket(0x63, &[(0x09, 0x01), (0x20, 0x50)]));
}

/// Third fix round, point 4: a take between two stop calls of the service's
/// stop gives no fresh time: 4.2 s after its moment no begin goes. Since the
/// fifth fix round (point 2a) such a take starts no hold at all.
#[test]
fn a_take_between_two_stop_calls_gives_no_fresh_time() {
    let (clock, kit) = clocked_kit();
    let chips = [(1, kingston(0x11)), (3, kingston(0x11))];
    let (rig, mut devs) = kingston_sticks(&chips, kit.clone());
    for dev in &mut devs {
        dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    }
    clock.advance(Duration::from_secs(2));
    let moment = clock.now();
    kit.ending.set(moment);
    devs[0].stop().unwrap();
    rig.mock.take_log();
    let e = devs[0].start().unwrap_err().to_string();
    assert!(e.contains(kingston::SERVICE_STOPS), "{e}");
    assert!(rig.take_log().is_empty(), "no hold");
    clock.advance(moment + Duration::from_millis(4200) - clock.now());
    rig.mock.take_log();
    devs[1].stop().unwrap();
    assert!(rig.take_log().is_empty());
    assert_eq!(chips[1].1.reg(0x09), 0x10, "it keeps Candela's colours");
}

/// Third fix round, point 5, Kingston: a lighting program seen part way through
/// a bracket (by any stick of the kit) leaves the rest of its writes out; the end
/// goes at once, and nothing after it, in a frame and in a hand-back.
#[test]
fn a_lighting_program_seen_part_way_through_a_kingston_bracket_gets_its_end_and_nothing_after() {
    for at_stop in [false, true] {
        let chip = kingston_lit_by_another();
        let (rig, mut dev) = kingston_rig(&chip);
        if at_stop {
            dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
            rig.mock.take_log();
        }
        let seen = rig.run.kit.seen.clone();
        let at = if at_stop { 0x55 } else { 0x50 };
        rig.mock.set_hook(move |op| {
            if matches!(op, Op::WriteByteData { cmd, .. } if *cmd == at) {
                seen.looked(&["OpenRGB"]);
            }
            None
        });
        let log = if at_stop {
            dev.stop().unwrap();
            rig.take_log()
        } else {
            let e = dev.write_frame(&[rgb(1, 2, 3); 12]).unwrap_err().to_string();
            assert!(e.contains("OpenRGB is running"), "{e}");
            rig.take_log()
        };
        let want: Vec<(u8, u8)> = if at_stop {
            (0x50..=0x55).map(|r| (r, r)).collect()
        } else {
            vec![(0x09, 0x10), (0x20, 0x64)]
        };
        let mut expect = bracket(0x61, &want);
        if !at_stop {
            expect.insert(3, log[3].clone());
            assert!(log[3].starts_with("W 61: 50 "), "{log:?}");
        }
        assert_eq!(log, expect, "at stop {at_stop}");
        assert!(rig.run.kit.owed.get(0x61).is_empty());
        assert!(dev.write_frame(&[rgb(9, 9, 9); 12]).is_err());
        dev.stop().unwrap();
        assert!(rig.take_log().is_empty(), "at stop {at_stop}: nothing after it");
    }
}

/// Nit: a new search gives a Kingston stick five tries again.
#[test]
fn a_new_search_clears_a_kingston_sticks_failed_tries() {
    let chip = kingston(0x11);
    let (mut rig, _dev) = kingston_rig(&chip);
    for _ in 0..4 {
        rig.run.kit.fails.add(0x61);
    }
    rig.run.new_search_asked = true;
    rig.detect(&settings(|s| s.kingston = true), &board(Memory::Ddr5, &[Maker::Kingston]));
    assert_eq!(rig.run.kit.fails.add(0x61), 1);
}

/// Nit: a given-up stick whose end the gate can't let through before the next
/// search (here: the bus's state changed since) has it dropped, with one line;
/// later stops find nothing owed and send nothing.
#[test]
fn a_given_up_sticks_end_the_gate_refuses_is_dropped_once() {
    let chip = kingston(0x11);
    let (rig, mut dev) = kingston_rig(&chip);
    chip.fail_writes(0x50, 5);
    busy_from(&rig.mock, writes(0x08, 0x44), 0);
    let e = dev.write_frame(&[rgb(1, 2, 3); 12]).unwrap_err().to_string();
    assert!(e.contains("failed five times"), "{e}");
    assert!(!rig.run.kit.owed.get(0x61).is_empty(), "its end missed the lock");
    rig.run.epoch.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    rig.mock.take_log();
    let e = dev.stop().unwrap_err().to_string();
    assert!(e.contains("can't go out before the next search") && e.contains("may be open"), "{e}");
    assert!(rig.run.kit.owed.get(0x61).is_empty());
    dev.stop().unwrap();
    assert!(rig.take_log().is_empty());
}

/// The kit's mark of the service's stop goes away at a search once the
/// service's wait for that stop is over (the service lives on), not sooner.
#[test]
fn the_services_mark_goes_away_at_a_search_after_its_wait() {
    let ending = kingston::Ending::default();
    let at = Instant::now();
    ending.set(at);
    ending.set(at + Duration::from_secs(1));
    assert_eq!(ending.get(), Some(at), "never moved");
    ending.search_at(at + kingston::STOP_WAIT - Duration::from_millis(1));
    assert_eq!(ending.get(), Some(at));
    ending.search_at(at + kingston::STOP_WAIT);
    assert_eq!(ending.get(), None);
}

/// Third fix round, point 2: once the service stops, no hold of the kit starts
/// 4.5 s after its moment or later, not even the first try of an owed end: a
/// stop call that comes 4.8 s after it sends nothing, and says the bracket may
/// be open.
#[test]
fn no_kingston_hold_starts_late_in_the_services_wait() {
    let (clock, kit) = clocked_kit();
    let (rig, mut devs) = kingston_sticks(&[(1, kingston(0x11))], kit.clone());
    devs[0].write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    clock.advance(Duration::from_secs(2));
    // Its end missed the lock in a frame: owed.
    busy_from(&rig.mock, writes(0x08, 0x44), 0);
    assert!(devs[0].write_frame(&[rgb(1, 1, 1); 12]).is_err());
    rig.mock.clear_lock_miss();
    assert!(!rig.run.kit.owed.get(0x61).is_empty());
    kit.ending.set(clock.now());
    clock.advance(Duration::from_millis(4800));
    rig.mock.take_log();
    let e = devs[0].stop().unwrap_err().to_string();
    assert!(e.contains("may be open"), "{e}");
    assert!(rig.take_log().is_empty());
}

// ---------------------------------------------------------------------------
// The fourth fix round (fix-memory-kingston-hyperx-4.md, points 1 to 4)

/// Fourth fix round, point 1 (the fifth review's E3): the hand-back's last write
/// fails for the fourth time just before the 4 s, after PawnIO's whole wait for
/// the SMBus mutex and a transfer of 150 ms. The 120 ms pause after a fourth
/// failure would have pushed the end past the service's 4.5 s; with no pause
/// when the next try can't start before the 4 s, the end is tried, and goes out.
#[test]
fn the_end_of_a_hand_back_whose_last_write_failed_just_before_the_4_s_is_tried() {
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
    let (clock, kit) = clocked_kit();
    let chip = kingston_lit_by_another();
    let (rig, mut devs) = kingston_sticks(&[(1, chip.clone())], kit.clone());
    devs[0].write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    clock.advance(Duration::from_secs(2));
    let moment = clock.now();
    kit.ending.set(moment);
    rig.mock.take_log();
    let (moved, tries) = (Arc::clone(&clock), Arc::new(AtomicU32::new(0)));
    let seen = Arc::clone(&tries);
    rig.mock.set_hook(move |op| {
        if !matches!(op, Op::WriteByteData { cmd: 0x20, value: 0x50, .. }) {
            return None;
        }
        let n = seen.fetch_add(1, SeqCst);
        if n == 0 {
            // The pauses after three failures (30, 60 and 90 ms) bring the fourth
            // try to 10 ms before the 4 s.
            let first = moment + kingston::BACK_BUDGET - Duration::from_millis(190);
            moved.advance(first.saturating_duration_since(moved.now()));
        }
        if n == 3 {
            moved.advance(crate::sysmutex::LOCK_TIMEOUT + Duration::from_millis(150));
        }
        (n < 4).then(|| Err(DeviceError::Io("no acknowledge".into())))
    });
    devs[0].stop().unwrap();
    let log = rig.take_log();
    assert_eq!(tries.load(SeqCst), 4, "{log:?}");
    assert_eq!(log.last().map(String::as_str), Some("W 61: 08 44"), "{log:?}");
    assert_eq!(chip.reg(0x08), 0x44);
    assert!(rig.run.kit.owed.get(0x61).is_empty());
    assert!(!rig.run.kit.given_up.has(0x61));
}

/// Fourth fix round, point 2: while the memory bus is paused nothing reaches it,
/// and that is no failed try: a Kingston end owed at a stop stays owed, the stop
/// says the bracket may be open, and the stick isn't given up, however many
/// stop calls of a pause come. Nothing goes to the bus meanwhile; once it runs
/// again the end goes first. The service's stop on a paused bus: see
/// [`the_services_stop_on_a_paused_memory_bus_sends_nothing_and_leaves_the_end_owed`].
#[test]
fn a_paused_memory_bus_leaves_a_kingston_end_owed_and_the_stick_not_given_up() {
    let chip = kingston(0x11);
    let (rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    // Its end missed the lock in a frame: owed.
    busy_from(&rig.mock, writes(0x08, 0x44), 0);
    assert!(dev.write_frame(&[rgb(1, 1, 1); 12]).is_err());
    rig.mock.clear_lock_miss();
    assert!(!rig.run.kit.owed.get(0x61).is_empty());
    rig.mock.take_log();
    rig.mock.set_not_run(|_| true);
    for n in 0..6 {
        let e = dev.stop().unwrap_err().to_string();
        assert!(e.contains("the end of the bracket at 0x61 didn't go out") && e.contains("may be open"), "{n}: {e}");
        assert!(!rig.run.kit.owed.get(0x61).is_empty(), "{n}");
        assert!(!rig.run.kit.given_up.has(0x61), "{n}");
    }
    assert!(rig.take_log().is_empty(), "nothing reached the bus");
    rig.mock.set_not_run(|_| false);
    dev.start().unwrap();
    assert_eq!(rig.take_log().first().map(String::as_str), Some("W 61: 08 44"));
    assert!(rig.run.kit.owed.get(0x61).is_empty());
}

/// Fourth fix round, point 3: an SMBus mutex that came abandoned in the middle of
/// a hand-back (a sensor tool ended while it held it, as at a Windows shutdown):
/// the hold that met it sent nothing and the epoch moved on, so the identity is
/// read again within the stop's time and then the end goes out; the HyperX chip
/// likewise gets its closing pair. The stop doesn't say the bracket may be open.
#[test]
fn an_abandoned_mutex_in_a_hand_back_gets_the_identity_again_and_then_the_end() {
    // Kingston.
    let chip = kingston_lit_by_another();
    let (rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    rig.mock.take_log();
    abandon_at(&rig.mock, writes(0x55, 0x55));
    let e = dev.stop().unwrap_err().to_string();
    assert!(!e.contains("may be open"), "{e}");
    let mut want = lines(&["W 61: 08 53"]);
    want.extend((0x50..0x55).map(|r| format!("W 61: {r:02X} {r:02X}")));
    want.extend(kingston_identity_reads(0x61));
    want.push("W 61: 08 44".into());
    assert_eq!(rig.take_log(), want);
    assert_eq!(chip.reg(0x08), 0x44);
    assert!(rig.run.kit.owed.get(0x61).is_empty());
    // The HyperX chip.
    let chip = hyperx();
    let (rig, mut dev) = hyperx_started(&chip, kingston::Kit::new(Duration::ZERO, Duration::ZERO));
    dev.write_frame(&[rgb(1, 1, 1); 10]).unwrap();
    rig.mock.take_log();
    abandon_at(&rig.mock, writes(0xD1, 0x07));
    let e = dev.stop().unwrap_err().to_string();
    assert!(!e.contains("may be open"), "{e}");
    let mut want = lines(&["W 27: E1 01", "W 27: E3 05"]);
    want.extend(hyperx_identity_reads());
    want.extend(lines(&["W 27: E1 02", "W 27: E1 03"]));
    assert_eq!(rig.take_log(), want);
    assert!(rig.run.kit.owed.get(p::HYPERX).is_empty());
}

/// Fourth fix round, point 3: the same when the hold that meets the abandoned
/// mutex is the end's own: the identity again, then the end once more; the
/// hand-back is whole, so the stop is fine.
#[test]
fn an_abandoned_mutex_at_a_hand_backs_end_gets_the_identity_again_and_the_end_once_more() {
    let chip = kingston_lit_by_another();
    let (rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    rig.mock.take_log();
    abandon_at(&rig.mock, writes(0x08, 0x44));
    dev.stop().unwrap();
    let mut want = bracket(0x61, &its_own_colours());
    let end = want.pop().unwrap();
    want.extend(kingston_identity_reads(0x61));
    want.push(end);
    assert_eq!(rig.take_log(), want);
    assert_eq!((chip.reg(0x08), chip.reg(0x20)), (0x44, 0x50));
    assert!(rig.run.kit.owed.get(0x61).is_empty());
}

/// Fourth fix round, point 1, for the HyperX chip: its closing pair is two
/// writes, so its hand-back's writes keep to the 4 s less one hold. Its last
/// rainbow write misses the SMBus lock until then, and the pair's first write
/// takes a whole hold (PawnIO's wait and a 200 ms transfer): the pair's first
/// write starts while one hold and 15 ms are left before the service's 4.5 s
/// (fifth fix round, point 1), its second before the 4.5 s, and the pair goes out.
#[test]
fn both_writes_of_a_hyperx_closing_pair_start_inside_the_services_time() {
    let (clock, kit) = clocked_kit();
    let chip = hyperx();
    let (rig, mut dev) = hyperx_started(&chip, kit.clone());
    dev.write_frame(&[rgb(1, 1, 1); 10]).unwrap();
    clock.advance(Duration::from_secs(2));
    let moment = clock.now();
    kit.ending.set(moment);
    rig.mock.take_log();
    let missed = Arc::clone(&clock);
    rig.mock.set_lock_miss(move |ops| {
        let kept = writes(0xD2, 0xD0)(ops);
        if kept {
            missed.advance(crate::sysmutex::LOCK_TIMEOUT);
        }
        kept
    });
    let (slow, at) = (Arc::clone(&clock), Arc::new(Mutex::new(Vec::new())));
    let seen = Arc::clone(&at);
    rig.mock.set_hook(move |op| {
        if let Op::WriteByteData { cmd: 0xE1, value: value @ (0x02 | 0x03), .. } = op {
            seen.lock().unwrap().push(slow.now());
            if *value == 0x02 {
                slow.advance(kingston::HOLD);
            }
        }
        None
    });
    dev.stop().unwrap();
    assert_eq!(rig.take_log(), lines(&["W 27: E1 01", "W 27: E3 05", "W 27: D1 07", "W 27: E1 02", "W 27: E1 03"]));
    let pair: Vec<Duration> = at.lock().unwrap().iter().map(|t| *t - moment).collect();
    assert!(pair.len() == 2 && pair[1] < kingston::LAST_TRY, "{pair:?}");
    assert!(pair[0] + kingston::HOLD + kingston::WAIT < kingston::LAST_TRY, "{pair:?}");
    assert!(rig.run.kit.owed.get(p::HYPERX).is_empty());
}

/// Fourth fix round, point 3: when the identity can't be read again before the
/// service's time is up (its reads stop at the 4.5 s), the end isn't sent: it
/// stays owed, and the stop says that the bracket may be open, and why: the
/// time (fifth fix round, point 4).
#[test]
fn an_abandoned_mutex_in_a_hand_back_leaves_the_end_owed_when_the_identity_is_too_late() {
    let (clock, kit) = clocked_kit();
    let chip = kingston_lit_by_another();
    let (rig, mut devs) = kingston_sticks(&[(1, chip.clone())], kit.clone());
    devs[0].write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    clock.advance(Duration::from_secs(2));
    kit.ending.set(clock.now());
    rig.mock.take_log();
    abandon_at(&rig.mock, writes(0x55, 0x55));
    let slow = Arc::clone(&clock);
    rig.mock.set_hook(move |op| {
        if matches!(op, Op::ReadWordData { addr: 0x61, .. }) {
            slow.advance(Duration::from_millis(1200));
        }
        None
    });
    let e = devs[0].stop().unwrap_err().to_string();
    assert!(e.contains("the end of the bracket at 0x61 didn't go out") && e.contains("may be open"), "{e}");
    assert!(e.contains("couldn't be identified again before the time Candela has to stop ran out"), "{e}");
    assert!(!rig.run.kit.owed.get(0x61).is_empty());
    let log = rig.take_log();
    let reads: Vec<&String> = log.iter().filter(|l| l.starts_with("RW 61")).collect();
    assert_eq!(reads, kingston_identity_reads(0x61)[..4].iter().collect::<Vec<_>>(), "{log:?}");
    assert!(log.iter().all(|l| l != "W 61: 08 44"), "{log:?}");
}

/// The next hold of the one write `which` says yes to takes the SMBus mutex
/// abandoned, once.
fn abandon_at(mock: &MockBus, which: impl Fn(&[Op]) -> bool + Send + Sync + 'static) {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let (m, done) = (mock.clone(), AtomicBool::new(false));
    mock.set_lock_miss(move |ops| {
        if which(ops) && !done.swap(true, SeqCst) {
            m.abandon_mutex();
        }
        false
    });
}

/// [`TestClock`] whose sleeps also take a part of their time for real (1 in the
/// second number): for sticks stopped at once, each on a thread of its own, as
/// the service's workers stop them. Sleeps at the same time overlap, as real ones do:
/// added up, they used up a stop's four seconds on a slow computer.
struct ThreadsClock(Arc<TestClock>, u32);

impl kingston::Clock for ThreadsClock {
    fn now(&self) -> Instant {
        self.0.now()
    }

    fn sleep(&self, wait: Duration) {
        let end = kingston::Clock::now(&*self.0) + wait;
        std::thread::sleep(wait / self.1);
        self.0.reach(end);
    }
}

/// Fourth fix round, point 4: at the service's stop the ends the sticks of a kit
/// owe go before any hand-back bracket of the kit, and all of them go while there
/// is time; the hand-backs after them too.
#[test]
fn the_ends_a_kit_owes_go_before_any_of_its_hand_backs_at_a_stop() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let clock = TestClock::new();
    let threads = Arc::new(ThreadsClock(Arc::clone(&clock), 2));
    let kit = kingston::Kit::with_clock(kingston::WAIT, kingston::KIT_GAP, threads);
    let chips: Vec<(u8, SimKingston)> = (1..=3).map(|hid| (hid, kingston_lit_by_another())).collect();
    let (rig, mut devs) = kingston_sticks(&chips, kit.clone());
    for dev in &mut devs {
        dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    }
    // Every stick's next end misses the SMBus lock: owed.
    rig.mock.set_lock_miss(|ops| matches!(ops, [Op::WriteByteData { cmd: 0x08, value: 0x44, .. }]));
    for dev in &mut devs {
        assert!(dev.write_frame(&[rgb(1, 1, 1); 12]).is_err());
    }
    rig.mock.clear_lock_miss();
    for (hid, _) in &chips {
        assert!(!rig.run.kit.owed.get(0x60 + hid).is_empty(), "{hid}");
    }
    clock.advance(Duration::from_secs(2));
    kit.ending.set(clock.now());
    rig.mock.take_log();
    // As when the service stops every worker at once: the first end goes once
    // every stop call has counted its own.
    let (counted, waited) = (kit.clone(), AtomicBool::new(false));
    rig.mock.set_hook(move |op| {
        if matches!(op, Op::WriteByteData { cmd: 0x08, value: 0x44, .. }) && !waited.swap(true, SeqCst) {
            let give_up = Instant::now() + Duration::from_secs(10);
            while counted.ends() < 3 && Instant::now() < give_up {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        None
    });
    let stopped: Vec<DeviceResult<()>> = std::thread::scope(|s| {
        let stops: Vec<_> = devs.iter_mut().map(|dev| s.spawn(move || dev.stop())).collect();
        stops.into_iter().map(|stop| stop.join().unwrap()).collect()
    });
    for result in &stopped {
        assert!(result.is_ok(), "{result:?}");
    }
    let log = rig.take_log();
    let begin = log.iter().position(|l| l.ends_with("08 53")).expect("a hand-back");
    assert_eq!(log[..begin].iter().filter(|l| l.ends_with("08 44")).count(), 3, "the ends first: {log:?}");
    assert_eq!(log.iter().filter(|l| l.ends_with("08 53")).count(), 3, "every hand-back: {log:?}");
    for (hid, chip) in &chips {
        assert_eq!((chip.reg(0x50), chip.reg(0x73), chip.reg(0x20), chip.reg(0x08)), (0x50, 0x73, 0x50, 0x44), "{hid}");
    }
}

/// Fourth fix round, point 4: an end counts its own tries. A colour write fails
/// four times, then misses the SMBus lock (a frame stops there); the end that
/// follows still gets five tries: here the fifth goes out, and the stick isn't
/// given up.
#[test]
fn a_kingston_end_after_four_failed_tries_of_a_write_still_gets_its_five() {
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
    let chip = kingston(0x11);
    let (rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    rig.mock.take_log();
    chip.fail_writes(0x50, 4);
    let colour = AtomicU32::new(0);
    rig.mock.set_lock_miss(move |ops| writes_to(0x50)(ops) && colour.fetch_add(1, SeqCst) == 4);
    end_fails(&rig.mock, 4, DeviceError::Io("no acknowledge".into()));
    let e = dev.write_frame(&[rgb(7, 0, 0); 12]).unwrap_err();
    assert!(matches!(e, DeviceError::Timeout), "{e}");
    let mut want = lines(&["W 61: 08 53"]);
    want.extend(lines(&["W 61: 50 07"; 4]));
    want.extend(lines(&["W 61: 08 44"; 5]));
    assert_eq!(rig.take_log(), want);
    assert_eq!(chip.reg(0x08), 0x44);
    assert!(!rig.run.kit.given_up.has(0x61));
    assert!(rig.run.kit.owed.get(0x61).is_empty());
}

/// Fourth fix round, point 4: a stick given up whose begin got no reply (so the
/// gate saw no bracket there) still gets the end it owes while it is identified
/// in this epoch: the end goes out, nothing is dropped.
#[test]
fn a_given_up_sticks_end_goes_while_it_is_identified_without_a_begin_answered() {
    let chip = kingston(0x11);
    let (rig, mut dev) = kingston_rig(&chip);
    chip.fail_writes(0x08, 5);
    busy_from(&rig.mock, writes(0x08, 0x44), 0);
    let e = dev.write_frame(&[rgb(1, 2, 3); 12]).unwrap_err().to_string();
    assert!(e.contains("failed five times"), "{e}");
    assert!(!rig.run.kit.owed.get(0x61).is_empty(), "its end missed the lock");
    rig.mock.take_log();
    dev.stop().unwrap();
    assert_eq!(rig.take_log(), lines(&["W 61: 08 44"]));
    assert_eq!(chip.reg(0x08), 0x44);
    assert!(rig.run.kit.owed.get(0x61).is_empty());
}

/// Fourth fix round, point 4, the reviewer's case: a stick with nothing owed
/// would begin its hand-back at once, while another stick of the kit, whose stop
/// began first, still reads its identity before the end it owes. The hand-back
/// waits: that end goes out first.
#[test]
fn a_hand_back_waits_for_an_end_another_stick_of_the_kit_owes() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let clock = TestClock::new();
    let kit = kingston::Kit::with_clock(kingston::WAIT, kingston::KIT_GAP, Arc::new(ThreadsClock(Arc::clone(&clock), 2)));
    let chips: Vec<(u8, SimKingston)> = (1..=2).map(|hid| (hid, kingston_lit_by_another())).collect();
    let (rig, mut devs) = kingston_sticks(&chips, kit.clone());
    for dev in &mut devs {
        dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    }
    // The stick at 0x62 owes its end, and its identity is due again.
    rig.mock.set_lock_miss(|ops| matches!(ops, [Op::WriteByteData { cmd: 0x08, value: 0x44, .. }]));
    assert!(devs[1].write_frame(&[rgb(1, 1, 1); 12]).is_err());
    rig.mock.clear_lock_miss();
    assert!(!rig.run.kit.owed.get(0x62).is_empty() && rig.run.kit.owed.get(0x61).is_empty());
    rig.run.session.upgrade().unwrap().forget(0x62);
    clock.advance(Duration::from_secs(2));
    kit.ending.set(clock.now());
    rig.mock.take_log();
    // Its first identity read waits until the other stick's hand-back began, or
    // a tenth of a second.
    let (reading, began) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (read, begin) = (Arc::clone(&reading), Arc::clone(&began));
    rig.mock.set_hook(move |op| {
        match op {
            Op::WriteByteData { addr: 0x61, cmd: 0x08, value: 0x53 } => begin.store(true, SeqCst),
            Op::ReadWordData { addr: 0x62, cmd: 0x01 } if !read.swap(true, SeqCst) => {
                let until = Instant::now() + Duration::from_millis(100);
                while !begin.load(SeqCst) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            _ => {}
        }
        None
    });
    let (first, second) = devs.split_at_mut(1);
    let stopped: Vec<DeviceResult<()>> = std::thread::scope(|s| {
        let owing = s.spawn(|| second[0].stop());
        while !reading.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let other = s.spawn(|| first[0].stop());
        vec![owing.join().unwrap(), other.join().unwrap()]
    });
    for result in &stopped {
        assert!(result.is_ok(), "{result:?}");
    }
    let log = rig.take_log();
    let at = |line: &str| log.iter().position(|l| l == line).unwrap_or_else(|| panic!("{line}: {log:?}"));
    assert!(at("W 62: 08 44") < at("W 61: 08 53"), "the owed end first: {log:?}");
    assert_eq!(log.iter().filter(|l| l.ends_with("08 53")).count(), 2, "both hand-backs: {log:?}");
}

// ---------------------------------------------------------------------------
// The fifth fix round (fix-memory-kingston-hyperx-5.md, points 1 to 4)

/// Fifth fix round, point 1, the review's case: at the service's stop the
/// rainbow is done at 3.6 s, and a sensor tool keeps the SMBus mutex for the
/// pair's first write until 4.44 s; the try then would get it at 4.65 s, too
/// late for the second. No try of the first write starts unless one hold and
/// 15 ms are left before the 4.5 s: neither write is sent, both stay owed, and
/// the stop says the last frame may be open.
#[test]
fn a_hyperx_closing_pair_isnt_begun_when_its_second_write_couldnt_start_in_time() {
    let (clock, kit) = clocked_kit();
    let chip = hyperx();
    let (rig, mut dev) = hyperx_started(&chip, kit.clone());
    dev.write_frame(&[rgb(1, 1, 1); 10]).unwrap();
    clock.advance(Duration::from_secs(2));
    let moment = clock.now();
    kit.ending.set(moment);
    rig.mock.take_log();
    let (missed, kept_until) = (Arc::clone(&clock), moment + Duration::from_millis(4440));
    rig.mock.set_lock_miss(move |ops| {
        let kept = writes(0xE1, 0x02)(ops) && missed.now() < kept_until;
        if kept {
            missed.advance(crate::sysmutex::LOCK_TIMEOUT);
        }
        kept
    });
    let slow = Arc::clone(&clock);
    rig.mock.set_hook(move |op| {
        match op {
            Op::WriteByteData { cmd: 0xD2, value: 0xD0, .. } => {
                slow.advance((moment + Duration::from_millis(3600)).saturating_duration_since(slow.now()));
            }
            // PawnIO got the mutex 210 ms into its wait.
            Op::WriteByteData { cmd: 0xE1, value: 0x02, .. } => slow.advance(Duration::from_millis(210)),
            _ => {}
        }
        None
    });
    let e = dev.stop().unwrap_err().to_string();
    assert!(e.contains("closing pair didn't go out") && e.contains("may be open"), "{e}");
    assert_eq!(rig.take_log(), lines(&["W 27: E1 01", "W 27: E3 05", "W 27: D1 07", "W 27: D2 D0"]));
    assert_eq!(rig.run.kit.owed.get(p::HYPERX), [(0xE1, 0x02), (0xE1, 0x03)]);
    assert!(clock.now() - moment < kingston::LAST_TRY, "back before the 4.5 s");
}

/// The first two sticks are stopped, each on a thread of its own, as the
/// service's workers stop them: the second once `go` is set.
fn stop_two(devs: &mut [Box<dyn Device>], go: &std::sync::atomic::AtomicBool) -> Vec<DeviceResult<()>> {
    use std::sync::atomic::Ordering::SeqCst;
    let (first, second) = devs.split_at_mut(1);
    std::thread::scope(|s| {
        let one = s.spawn(|| first[0].stop());
        let two = s.spawn(|| {
            let give_up = Instant::now() + Duration::from_secs(10);
            while !go.load(SeqCst) && Instant::now() < give_up {
                std::thread::sleep(Duration::from_millis(1));
            }
            second[0].stop()
        });
        vec![one.join().unwrap(), two.join().unwrap()]
    })
}

/// Fifth fix round, point 2a, the review's case: two sticks at the service's
/// stop; the one at 0x63 must read its identity again, and a sensor tool keeps
/// the SMBus mutex for its reads. The stick at 0x61 starts its last hand-back
/// write just before the 4 s, and that write misses the lock once. Were 0x63's
/// reads let onto the bus meanwhile, one would wait ahead of that write in the
/// bus thread's queue and push the end past 4.5 s. The reads wait for their turn
/// on the kit instead: nothing of 0x63 between 0x61's begin and end, and the end
/// goes out in time.
#[test]
fn a_kit_sticks_identity_reads_at_a_stop_wait_for_the_other_sticks_hand_back() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let clock = TestClock::new();
    let kit = kingston::Kit::with_clock(kingston::WAIT, kingston::KIT_GAP, Arc::new(ThreadsClock(Arc::clone(&clock), 2)));
    let chips: Vec<(u8, SimKingston)> = [1, 3].iter().map(|&hid| (hid, kingston_lit_by_another())).collect();
    let (rig, mut devs) = kingston_sticks(&chips, kit.clone());
    for dev in &mut devs {
        dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    }
    rig.run.session.upgrade().unwrap().forget(0x63);
    clock.advance(Duration::from_secs(2));
    let moment = clock.now();
    kit.ending.set(moment);
    rig.mock.take_log();
    // Every hold, in the order the bus thread runs them.
    let holds: Arc<Mutex<Vec<String>>> = Arc::default();
    let (seen, missed, first_read, last_write) =
        (Arc::clone(&holds), Arc::clone(&clock), AtomicBool::new(true), AtomicBool::new(true));
    rig.mock.set_lock_miss(move |ops| {
        seen.lock().unwrap().push(ops.iter().map(wire).collect::<Vec<_>>().join(" "));
        let read = matches!(ops, [Op::ReadWordData { addr: 0x63, .. }]);
        if read && first_read.swap(false, SeqCst) {
            // The last write has its place in the queue behind this read by now.
            std::thread::sleep(Duration::from_millis(50));
        }
        let kept = read || (writes(0x20, 0x50)(ops) && last_write.swap(false, SeqCst));
        if kept {
            missed.advance(crate::sysmutex::LOCK_TIMEOUT);
        }
        kept
    });
    let (go, moved) = (Arc::new(AtomicBool::new(false)), Arc::clone(&clock));
    let started = Arc::clone(&go);
    rig.mock.set_hook(move |op| {
        if matches!(op, Op::WriteByteData { addr: 0x61, cmd: 0x73, .. }) {
            moved.advance((moment + Duration::from_millis(3970)).saturating_duration_since(moved.now()));
            // The other stick's stop begins, and has time to ask for its first read.
            started.store(true, SeqCst);
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    });
    let stopped = stop_two(&mut devs, &go);
    assert!(stopped[0].is_ok(), "{stopped:?}");
    let log = rig.take_log();
    assert!(log.iter().any(|l| l == "W 61: 08 44"), "{log:?}");
    assert_eq!(chips[0].1.reg(0x08), 0x44);
    let holds = holds.lock().unwrap().clone();
    let at = |line: &str| holds.iter().position(|l| l == line).unwrap_or_else(|| panic!("{line}: {holds:?}"));
    let bracket = &holds[at("W 61: 08 53")..=at("W 61: 08 44")];
    assert!(bracket.iter().all(|l| !l.starts_with("RW 63")), "0x63's reads waited: {holds:?}");
}

/// Fifth fix round, point 2b: the hand-back's last write starts just before the
/// 4 s, and its hold takes longer than the checks reckon with (PawnIO's whole
/// wait and a 400 ms transfer). The end of the bracket this stop call began still
/// gets one try past the 4.5 s, and goes out; when that try fails, no second one
/// starts and the stop says the bracket may be open. The HyperX chip's second
/// pair write likewise, after a first that went out in time and took long.
#[test]
fn what_a_stop_call_opened_gets_its_one_closing_try_whatever_the_clock_says() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    for end_fails in [false, true] {
        let (clock, kit) = clocked_kit();
        let chip = kingston_lit_by_another();
        let (rig, mut devs) = kingston_sticks(&[(1, chip.clone())], kit.clone());
        devs[0].write_frame(&[rgb(0, 0, 0); 12]).unwrap();
        clock.advance(Duration::from_secs(2));
        let moment = clock.now();
        kit.ending.set(moment);
        rig.mock.take_log();
        let (slow, once) = (Arc::clone(&clock), AtomicBool::new(true));
        rig.mock.set_hook(move |op| match op {
            Op::WriteByteData { cmd: 0x73, .. } => {
                slow.advance((moment + Duration::from_millis(3970)).saturating_duration_since(slow.now()));
                None
            }
            Op::WriteByteData { cmd: 0x20, value: 0x50, .. } => {
                slow.advance(crate::sysmutex::LOCK_TIMEOUT + Duration::from_millis(400));
                None
            }
            Op::WriteByteData { cmd: 0x08, value: 0x44, .. } if end_fails && once.swap(false, SeqCst) => {
                Some(Err(DeviceError::Io("no acknowledge".into())))
            }
            _ => None,
        });
        let stopped = devs[0].stop();
        let log = rig.take_log();
        assert_eq!(log.iter().filter(|l| *l == "W 61: 08 44").count(), 1, "one try: {log:?}");
        assert!(clock.now() - moment > kingston::LAST_TRY, "past the 4.5 s");
        if end_fails {
            let e = stopped.unwrap_err().to_string();
            assert!(e.contains("may be open"), "{e}");
            assert!(!rig.run.kit.owed.get(0x61).is_empty());
            assert!(!rig.run.kit.given_up.has(0x61));
        } else {
            assert!(stopped.is_ok(), "{stopped:?}");
            assert_eq!(log, bracket(0x61, &its_own_colours()));
            assert!(rig.run.kit.owed.get(0x61).is_empty());
        }
    }
    // The HyperX chip.
    let (clock, kit) = clocked_kit();
    let chip = hyperx();
    let (rig, mut dev) = hyperx_started(&chip, kit.clone());
    dev.write_frame(&[rgb(1, 1, 1); 10]).unwrap();
    clock.advance(Duration::from_secs(2));
    let moment = clock.now();
    kit.ending.set(moment);
    rig.mock.take_log();
    let slow = Arc::clone(&clock);
    rig.mock.set_hook(move |op| {
        match op {
            Op::WriteByteData { cmd: 0xD2, value: 0xD0, .. } => {
                slow.advance((moment + Duration::from_millis(3500)).saturating_duration_since(slow.now()));
            }
            Op::WriteByteData { cmd: 0xE1, value: 0x02, .. } => slow.advance(Duration::from_millis(1050)),
            _ => {}
        }
        None
    });
    dev.stop().unwrap();
    assert!(clock.now() - moment > kingston::LAST_TRY, "past the 4.5 s");
    assert_eq!(rig.take_log(), hyperx_rainbow());
    assert_eq!(chip.reg(0xE1), 0x03);
    assert!(rig.run.kit.owed.get(p::HYPERX).is_empty());
}

/// Fifth fix round, point 3: only a bracket's own end starts with no failed
/// tries. An end that failed four times and then missed the lock is owed, and
/// sent at the next take, where it fails once more: the fifth failure in all
/// gives the stick up.
#[test]
fn an_owed_end_that_failed_four_times_is_given_up_at_its_fifth_failure_at_the_next_take() {
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
    let chip = kingston(0x11);
    let (rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    rig.mock.take_log();
    end_fails(&rig.mock, 5, DeviceError::Io("no acknowledge".into()));
    let ends = AtomicU32::new(0);
    rig.mock.set_lock_miss(move |ops| writes(0x08, 0x44)(ops) && ends.fetch_add(1, SeqCst) == 4);
    assert!(dev.write_frame(&[rgb(1, 1, 1); 12]).is_err());
    assert!(!rig.run.kit.owed.get(0x61).is_empty(), "its end is owed");
    assert!(!rig.run.kit.given_up.has(0x61));
    rig.mock.take_log();
    let e = dev.start().unwrap_err().to_string();
    assert!(e.contains("failed five times"), "{e}");
    assert_eq!(rig.take_log(), lines(&["W 61: 08 44"]), "one try at the take");
    assert!(rig.run.kit.given_up.has(0x61));
    assert!(rig.run.kit.owed.get(0x61).is_empty());
}

/// Fifth fix round, point 4: the service's stop on a paused memory bus. Nothing
/// reaches the bus, the owed end stays owed, each stop call (the service's and
/// its worker's extra one) says the bracket may be open, and the stick isn't
/// given up.
#[test]
fn the_services_stop_on_a_paused_memory_bus_sends_nothing_and_leaves_the_end_owed() {
    let chip = kingston(0x11);
    let (rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    busy_from(&rig.mock, writes(0x08, 0x44), 0);
    assert!(dev.write_frame(&[rgb(1, 1, 1); 12]).is_err());
    rig.mock.clear_lock_miss();
    assert!(!rig.run.kit.owed.get(0x61).is_empty());
    rig.mock.take_log();
    rig.mock.set_not_run(|_| true);
    rig.run.kit.ending.set(Instant::now());
    for n in 0..2 {
        let e = dev.stop().unwrap_err().to_string();
        assert!(e.contains("the end of the bracket at 0x61 didn't go out") && e.contains("may be open"), "{n}: {e}");
        assert!(!rig.run.kit.owed.get(0x61).is_empty(), "{n}");
        assert!(!rig.run.kit.given_up.has(0x61), "{n}");
    }
    assert!(rig.take_log().is_empty(), "nothing reached the bus");
}

/// Fifth fix round, point 4: a HyperX write whose hold never reached the bus (a
/// paused memory bus) sent nothing: a frame or a hand-back whose first write is
/// such a hold owes no closing pair for it.
#[test]
fn a_hyperx_write_that_never_reached_the_bus_owes_no_closing_pair() {
    let chip = hyperx();
    let (rig, mut dev) = hyperx_started(&chip, kingston::Kit::new(Duration::ZERO, Duration::ZERO));
    dev.write_frame(&[rgb(1, 1, 1); 10]).unwrap();
    rig.mock.take_log();
    rig.mock.set_not_run(|_| true);
    let e = dev.write_frame(&[rgb(2, 2, 2); 10]).unwrap_err().to_string();
    assert!(e.contains("paused"), "{e}");
    assert!(rig.run.kit.owed.get(p::HYPERX).is_empty());
    let e = dev.stop().unwrap_err().to_string();
    assert!(e.contains("paused") && !e.contains("may be open"), "{e}");
    assert!(rig.run.kit.owed.get(p::HYPERX).is_empty());
    assert!(rig.take_log().is_empty(), "nothing reached the bus");
}

/// Fifth fix round, point 2a: a take under way when the service stops starts no
/// more reads: the identity read under way is the last hold. The stick isn't
/// counted as failing its identity test; its stop comes next.
#[test]
fn a_take_under_way_when_the_service_stops_starts_no_more_reads() {
    // Kingston.
    let chip = kingston(0x11);
    let (rig, mut dev) = kingston_rig(&chip);
    dev.write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    rig.run.session.upgrade().unwrap().forget(0x61);
    rig.mock.take_log();
    let kit = rig.run.kit.clone();
    rig.mock.set_hook(move |op| {
        if matches!(op, Op::ReadWordData { addr: 0x61, cmd: 0x01 }) {
            kit.ending.set(Instant::now());
        }
        None
    });
    let e = dev.write_frame(&[rgb(1, 1, 1); 12]).unwrap_err().to_string();
    assert!(e.contains(kingston::SERVICE_STOPS), "{e}");
    assert_eq!(rig.take_log(), lines(&["RW 61: 01"]));
    // The HyperX chip.
    let chip = hyperx();
    let (rig, mut dev) = hyperx_started(&chip, kingston::Kit::new(Duration::ZERO, Duration::ZERO));
    dev.write_frame(&[rgb(1, 1, 1); 10]).unwrap();
    rig.run.session.upgrade().unwrap().forget(p::HYPERX);
    rig.mock.take_log();
    let kit = rig.run.kit.clone();
    rig.mock.set_hook(move |op| {
        if matches!(op, Op::ReadByte { addr: p::HYPERX }) {
            kit.ending.set(Instant::now());
        }
        None
    });
    let e = dev.write_frame(&[rgb(2, 2, 2); 10]).unwrap_err().to_string();
    assert!(e.contains(kingston::SERVICE_STOPS), "{e}");
    assert_eq!(rig.take_log(), lines(&["RB 27"]));
}

/// Fifth fix round, point 2a: at a stop a stick that owes no end waits for the
/// ends the kit's stop calls owe before it takes its reads' turn, until its time
/// runs out; one that owes an end doesn't wait. (That no gap counts from the
/// reads: [`a_stops_identity_reads_count_no_gap_before_the_hand_backs_begin`].)
#[test]
fn a_stops_reads_turn_waits_for_the_kits_owed_ends_unless_it_owes_one() {
    let (clock, kit) = clocked_kit();
    let end = kit.end_first();
    let until = clock.now() + Duration::from_millis(100);
    assert!(kit.reads_turn(true, until).is_some(), "an end owed: no wait");
    assert!(kit.reads_turn(false, until).is_none(), "waited for the owed end");
    assert!(clock.now() >= until);
    drop(end);
    let at = clock.now();
    drop(kit.reads_turn(false, at).expect("no end owed"));
    assert_eq!(clock.now(), at, "no end owed: no wait");
}

/// Fifth fix round, put back: once the service stops only a Kingston stick and
/// the HyperX chip refuse a frame and a take. An ENE DDR5 stick still takes both
/// (Corsair DDR4: `tests/corsair.rs`), as at the session's end on Windows, whose
/// look comes after the mark.
#[test]
fn after_the_services_mark_only_kingston_and_hyperx_refuse_a_frame_and_a_take() {
    // ENE DDR5.
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0));
    rig.mock.attach(0x71, ene("AUDA0-E6K5-0101", 8));
    let mut found = rig.detect(&settings(|s| s.ene_ddr5 = true), &board(Memory::Ddr5, &[Maker::GSkill]));
    let dev = &mut found.devices[0];
    rig.run.kit.ending.set(Instant::now());
    rig.mock.take_log();
    dev.start().unwrap();
    let log = rig.take_log();
    assert!(log.iter().any(|l| l.starts_with("W 71")), "the take: {log:?}");
    dev.write_frame(&[rgb(1, 2, 3); 8]).unwrap();
    let log = rig.take_log();
    assert!(log.iter().any(|l| l.starts_with("W 71") || l.starts_with("BW 71")), "the frame: {log:?}");
    // Kingston.
    let chip = kingston(0x11);
    let (rig, mut dev) = kingston_rig(&chip);
    rig.run.kit.ending.set(Instant::now());
    for e in [dev.write_frame(&[rgb(1, 2, 3); 12]).unwrap_err(), dev.start().unwrap_err()] {
        assert!(e.to_string().contains(kingston::SERVICE_STOPS), "{e}");
    }
    assert!(rig.take_log().is_empty());
    // The HyperX chip.
    let chip = hyperx();
    let (rig, mut dev) = hyperx_started(&chip, kingston::Kit::new(Duration::ZERO, Duration::ZERO));
    rig.run.kit.ending.set(Instant::now());
    for e in [dev.write_frame(&[rgb(1, 2, 3); 10]).unwrap_err(), dev.start().unwrap_err()] {
        assert!(e.to_string().contains(kingston::SERVICE_STOPS), "{e}");
    }
    assert!(rig.take_log().is_empty());
}

// ---------------------------------------------------------------------------
// The sixth fix round (fix-memory-kingston-hyperx-6.md, points 4 and 5)

/// Sixth fix round, point 4 (point 1's case): an SMBus mutex that came abandoned
/// in a hand-back, and the identity read again before the end, its reads
/// starting just before the service's 4.5 s and the last taking a whole hold.
/// The end's closing try still goes out, past the 4.5 s, and the end is owed no
/// more.
#[test]
fn the_closing_try_after_an_identity_read_again_at_a_stop_goes_out_past_the_services_time() {
    let (clock, kit) = clocked_kit();
    let chip = kingston_lit_by_another();
    let (rig, mut devs) = kingston_sticks(&[(1, chip.clone())], kit.clone());
    devs[0].write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    clock.advance(Duration::from_secs(2));
    let moment = clock.now();
    kit.ending.set(moment);
    rig.mock.take_log();
    abandon_at(&rig.mock, writes(0x55, 0x55));
    let (slow, at) = (Arc::clone(&clock), Arc::new(Mutex::new(Vec::new())));
    let seen = Arc::clone(&at);
    rig.mock.set_hook(move |op| {
        match op {
            Op::ReadWordData { addr: 0x61, cmd: 0x01 } => {
                slow.advance((moment + Duration::from_millis(4450)).saturating_duration_since(slow.now()));
            }
            // The last identity read takes a whole hold (PawnIO's wait and a
            // 200 ms transfer).
            Op::ReadWordData { addr: 0x61, cmd: 0x06 } => {
                seen.lock().unwrap().push(slow.now());
                slow.advance(kingston::HOLD);
            }
            Op::WriteByteData { addr: 0x61, cmd: 0x08, value: 0x44 } => seen.lock().unwrap().push(slow.now()),
            _ => {}
        }
        None
    });
    let e = devs[0].stop().unwrap_err().to_string();
    assert!(!e.contains("may be open"), "{e}");
    let mut want = lines(&["W 61: 08 53"]);
    want.extend((0x50..0x55).map(|r| format!("W 61: {r:02X} {r:02X}")));
    want.extend(kingston_identity_reads(0x61));
    want.push("W 61: 08 44".into());
    assert_eq!(rig.take_log(), want);
    let at: Vec<Duration> = at.lock().unwrap().iter().map(|t| *t - moment).collect();
    assert!(at.len() == 2 && at[0] < kingston::LAST_TRY, "the reads start in time: {at:?}");
    assert!(at[1] > kingston::LAST_TRY, "the closing try past the 4.5 s: {at:?}");
    assert_eq!(chip.reg(0x08), 0x44);
    assert!(rig.run.kit.owed.get(0x61).is_empty());
}

/// Sixth fix round, point 4 (point 2's rule at its edge): the HyperX chip's
/// closing pair, its first write sent by this stop call before the 4.5 s, its
/// second's closing try past them. When that try fails, and when it misses the
/// SMBus lock, it is the only one: no second try starts past the 4.5 s, the
/// write stays owed, and the stop says the last frame may be open.
#[test]
fn a_hyperx_closing_try_that_fails_or_misses_the_lock_is_the_only_one_and_stays_owed() {
    for kept in [false, true] {
        let (clock, kit) = clocked_kit();
        let chip = hyperx();
        let (rig, mut dev) = hyperx_started(&chip, kit.clone());
        dev.write_frame(&[rgb(1, 1, 1); 10]).unwrap();
        clock.advance(Duration::from_secs(2));
        let moment = clock.now();
        kit.ending.set(moment);
        rig.mock.take_log();
        let holds = lock_kept_from(&rig.mock, &clock, move |ops| kept && writes(0xE1, 0x03)(ops));
        let slow = Arc::clone(&clock);
        rig.mock.set_hook(move |op| match op {
            Op::WriteByteData { cmd: 0xD2, value: 0xD0, .. } => {
                slow.advance((moment + Duration::from_millis(3500)).saturating_duration_since(slow.now()));
                None
            }
            Op::WriteByteData { cmd: 0xE1, value: 0x02, .. } => {
                slow.advance(Duration::from_millis(1050));
                None
            }
            Op::WriteByteData { cmd: 0xE1, value: 0x03, .. } => Some(Err(DeviceError::Io("no acknowledge".into()))),
            _ => None,
        });
        let e = dev.stop().unwrap_err().to_string();
        assert!(e.contains("closing pair didn't go out") && e.contains("may be open"), "{kept}: {e}");
        let tries: Vec<Duration> = holds_of(&holds, "W 27: E1 03").iter().map(|t| *t - moment).collect();
        assert!(tries.len() == 1 && tries[0] > kingston::LAST_TRY, "{kept}: one try, past the 4.5 s: {tries:?}");
        let mut want = hyperx_rainbow();
        if kept {
            want.pop();
        }
        assert_eq!(rig.take_log(), want, "{kept}");
        assert_eq!(rig.run.kit.owed.get(p::HYPERX), [(0xE1, 0x03)], "{kept}");
    }
}

/// Sixth fix round, points 4 and 5: a first take's state reads that the
/// service's stop cuts off. No read starts after the mark, no state is kept,
/// and the take says that Candela is stopping, as for the identity reads, not
/// that a register couldn't be read.
#[test]
fn a_first_takes_state_reads_cut_off_by_the_services_mark_say_that_candela_stops() {
    let mut rig = Rig::new();
    rig.mock.attach(0x51, hub(0x00));
    rig.mock.attach(0x61, kingston(0x11));
    let on = settings(|s| s.kingston = true);
    let mut found = rig.detect(&on, &board(Memory::Ddr5, &[Maker::Kingston]));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    let mut dev = found.devices.remove(0);
    rig.mock.take_log();
    let kit = rig.run.kit.clone();
    rig.mock.set_hook(move |op| {
        if matches!(op, Op::ReadWordData { addr: 0x61, cmd: 0x09 }) {
            kit.ending.set(Instant::now());
        }
        None
    });
    let e = dev.start().unwrap_err().to_string();
    assert!(e.contains(kingston::SERVICE_STOPS) && !e.contains("couldn't be read"), "{e}");
    assert_eq!(rig.take_log(), lines(&["RW 61: 09"]));
    assert!(rig.run.kit.own.get(0x61).is_none(), "no state kept");
}

/// Sixth fix round, point 4: a stop's identity reads count no gap. A stick
/// whose identity is read again at its stop (the bus's state became unknown)
/// begins its hand-back right after the reads, not the kit's one second later.
#[test]
fn a_stops_identity_reads_count_no_gap_before_the_hand_backs_begin() {
    let (clock, kit) = clocked_kit();
    let chip = kingston_lit_by_another();
    let (rig, mut devs) = kingston_sticks(&[(1, chip.clone())], kit.clone());
    devs[0].write_frame(&[rgb(0, 0, 0); 12]).unwrap();
    clock.advance(Duration::from_secs(2));
    rig.run.session.upgrade().unwrap().forget(0x61);
    kit.ending.set(clock.now());
    rig.mock.take_log();
    let holds = lock_kept_from(&rig.mock, &clock, |_| false);
    devs[0].stop().unwrap();
    let mut want = kingston_identity_reads(0x61);
    want.extend(bracket(0x61, &its_own_colours()));
    assert_eq!(rig.take_log(), want);
    let (read, begin) = (holds_of(&holds, "RW 61: 06"), holds_of(&holds, "W 61: 08 53"));
    assert!(read.len() == 1 && begin.len() == 1, "{read:?} {begin:?}");
    assert!(begin[0] - read[0] < kingston::KIT_GAP, "no gap after the reads: {:?}", begin[0] - read[0]);
    assert!(rig.run.kit.owed.get(0x61).is_empty());
}

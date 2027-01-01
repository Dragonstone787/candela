//! Tests of the Elgato Wave driver, against a mock of the devices' endpoint 0.
//! Golden packets are description section 13's; the forbidden requests are
//! section 11's, one test or more per row.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use candela_core::{Device, DeviceError, OptionKind};
use serde_json::{Value, json};

use super::fields::{BAND_TYPES, fields};
use super::gate::Gate;
use super::models::{Firmware, Model, UPDATE_MODE, VID, opened};
use super::wire::{self, Fault, Link, Setup};
use super::*;

// ── The mock ────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
enum Sent {
    Claim,
    Release,
    Read(Setup),
    Write(Setup, Vec<u8>),
}

#[derive(Default)]
struct State {
    /// What the device answers, by (value, index).
    memory: HashMap<(u16, u16), Vec<u8>>,
    /// Requests that fail, by their setup.
    faults: HashMap<Setup, Fault>,
    /// Every request fails like this.
    all_fail: Option<Fault>,
    /// The claim fails like this.
    claim: Option<Fault>,
    /// Writes are acknowledged but change nothing.
    ignore_writes: bool,
    /// A Wave:3 whose feature unit 6 follows a gain written into its block.
    mirror_gain: bool,
    /// MK.2 firmware: answers as many bytes as asked for, padded with zeros.
    pad: bool,
    log: Vec<Sent>,
}

#[derive(Clone, Default)]
struct Mock(Arc<Mutex<State>>);

impl Mock {
    fn with(memory: Vec<((u16, u16), Vec<u8>)>) -> Self {
        let m = Mock::default();
        m.state().memory = memory.into_iter().collect();
        m
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    fn log(&self) -> Vec<Sent> {
        self.state().log.clone()
    }

    fn clear(&self) {
        self.state().log.clear();
    }

    fn writes(&self) -> Vec<(Setup, Vec<u8>)> {
        self.log()
            .into_iter()
            .filter_map(|s| match s {
                Sent::Write(setup, data) => Some((setup, data)),
                _ => None,
            })
            .collect()
    }

    fn reads(&self) -> Vec<Setup> {
        self.log()
            .into_iter()
            .filter_map(|s| match s {
                Sent::Read(setup) => Some(setup),
                _ => None,
            })
            .collect()
    }

    fn memory(&self, value: u16, index: u16) -> Vec<u8> {
        self.state().memory.get(&(value, index)).cloned().unwrap_or_default()
    }
}

impl Link for Mock {
    fn claim(&mut self) -> Result<(), Fault> {
        let mut s = self.state();
        s.log.push(Sent::Claim);
        match s.claim.clone() {
            Some(f) => Err(f),
            None => Ok(()),
        }
    }

    fn release(&mut self) {
        self.state().log.push(Sent::Release);
    }

    fn read(&mut self, setup: &Setup) -> Result<Vec<u8>, Fault> {
        let mut s = self.state();
        s.log.push(Sent::Read(*setup));
        if let Some(f) = s.all_fail.clone().or_else(|| s.faults.get(setup).cloned()) {
            return Err(f);
        }
        let mut r = s.memory.get(&(setup.value, setup.index)).cloned().ok_or(Fault::Stall)?;
        if s.pad {
            r.resize(usize::from(setup.length), 0);
        } else {
            r.truncate(usize::from(setup.length));
        }
        Ok(r)
    }

    fn write(&mut self, setup: &Setup, data: &[u8]) -> Result<(), Fault> {
        let mut s = self.state();
        s.log.push(Sent::Write(*setup, data.to_vec()));
        if let Some(f) = s.all_fail.clone().or_else(|| s.faults.get(setup).cloned()) {
            return Err(f);
        }
        if !s.ignore_writes {
            s.memory.insert((setup.value, setup.index), data.to_vec());
            if s.mirror_gain && setup.index == 0x3303 {
                s.memory.insert((0x0200, 0x0603), data[0..2].to_vec());
            }
        }
        Ok(())
    }
}

const FAST: Timing = Timing {
    settle: Duration::ZERO,
    quiet: Duration::ZERO,
    min_refresh: Duration::ZERO,
    min_meters: Duration::ZERO,
};

fn open_with(model: Model, mock: &Mock, timing: Timing) -> WaveDevice {
    let info = device_info(model, Some("TEST0001"), "1-2");
    WaveDevice::open(model, info, Box::new(mock.clone()), 0x0135, None, timing)
}

fn open(model: Model, mock: &Mock) -> WaveDevice {
    open_with(model, mock, FAST)
}

fn value(dev: &WaveDevice, key: &str) -> Value {
    dev.options().into_iter().find(|o| o.key == key).map(|o| o.value).unwrap_or(Value::Null)
}

fn has(dev: &WaveDevice, key: &str) -> bool {
    dev.options().iter().any(|o| o.key == key)
}

// ── Example blocks (section 13) ─────────────────────────────────────────────

const P1: [u8; 34] = [
    0x00, 0x28, 0x00, 0xEC, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0xF4, 0x00, 0x00, 0x19, 0x01, 0xFF, //
    0x00, 0x00, 0x00, 0x80, 0xFF, 0x00, 0x80, 0xFF, 0x00, 0x80, 0xFF, 0x01, 0x00, 0xFF, 0xA0, 0x00, //
    0x01, 0x00,
];
const P4: [u8; 16] = [0x00, 0x14, 0x00, 0xEC, 0x00, 0x01, 0x00, 0x80, 0xF9, 0x00, 0x00, 0x32, 0x01, 0x00, 0x00, 0x00];
const P7: [u8; 19] = [
    0x00, 0x0C, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xEE, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, //
    0x80, 0x80, 0x00,
];
const P9: [u8; 38] = [
    0x23, 0x08, 0x00, 0xD4, 0x20, 0x0A, 0x00, 0xC8, 0x00, 0x18, 0x32, 0xF4, 0x04, 0x0A, 0x00, 0x64, //
    0x00, 0x06, 0x01, 0x00, 0x50, 0x00, 0xED, 0x04, 0x0C, 0xE8, 0x03, 0x00, 0x04, 0xF8, 0xB8, 0x0B, //
    0x13, 0x08, 0x08, 0x10, 0x27, 0xFA,
];

fn identity(fw: Firmware) -> Vec<u8> {
    let mut b = vec![0u8; 117];
    b[5..8].copy_from_slice(&[fw.0, fw.1, fw.2]);
    b
}

fn wave_xlr() -> Mock {
    let mut info = vec![0u8; 51];
    info[6..9].copy_from_slice(&[1, 3, 5]);
    Mock::with(vec![((0x0000, 0x3303), P1.to_vec()), ((0x000A, 0x3303), info)])
}

fn wave3() -> Mock {
    let mut info = vec![0u8; 64];
    info[21..24].copy_from_slice(&[1, 2, 4]);
    let m = Mock::with(vec![
        ((0x0000, 0x3303), P4.to_vec()),
        ((0x000A, 0x3303), info),
        ((0x0200, 0x0603), vec![0x00, 0x14]),
    ]);
    m.state().mirror_gain = true;
    m
}

fn wave1() -> Mock {
    Mock::with(vec![((0x0000, 0x3303), P4.to_vec())])
}

fn dock(n: usize) -> Mock {
    let mut b = vec![0u8; n];
    b[0..2].copy_from_slice(&[0x00, 0x1E]);
    b[9..11].copy_from_slice(&[0x00, 0xF4]);
    Mock::with(vec![((0x0000, 0x3303), b)])
}

fn neo() -> Mock {
    Mock::with(vec![((0x0000, 0x3300), P7.to_vec())])
}

fn mk2(model: Model, bank: u8, fw: Firmware) -> Mock {
    let index = wire::bank_index(bank);
    let mut meters = vec![0u8; 21];
    meters[0] = 0x30;
    meters[1] = 0x28;
    meters[8] = 0x0C;
    meters[11] = 0x18;
    let mut status = vec![0u8; 17];
    status[0] = 0x01;
    let m = Mock::with(vec![
        ((0x0000, index), identity(fw)),
        ((0x0004, index), P9.to_vec()),
        ((0x0005, index), vec![0x30, 0x02]),
        ((0x0001, index), vec![0x00, 0, 0, 0, 0, 0]),
        ((0x0002, index), meters),
        ((0x0006, index), status),
    ]);
    if model != Model::XlrMk2 {
        m.state().memory.retain(|(v, _), _| *v != 0x0002 && *v != 0x0006);
    }
    m.state().pad = true;
    m
}

fn pro(fw: Firmware) -> Mock {
    let mut settings = vec![0u8; 80];
    settings[0] = 30;
    settings[38] = 0x2A;
    settings[76] = 10;
    settings[79] = 40;
    let levels = vec![0x30, 0, 0x50, 0, 0x10, 0, 0, 0];
    let m = Mock::with(vec![
        ((0x0000, 0x0103), identity(fw)),
        ((0x0004, 0x0103), settings),
        ((0x0005, 0x0103), levels),
    ]);
    m.state().pad = true;
    m
}

const FW_1015: Firmware = Firmware(1, 0, 15);
const FW_1014: Firmware = Firmware(1, 0, 14);

// ── Golden packets ──────────────────────────────────────────────────────────

#[test]
fn golden_1_reads_the_wave_xlr_config_and_decodes_it() {
    let m = wave_xlr();
    let dev = open(Model::WaveXlr, &m);
    assert_eq!(m.log()[0], Sent::Claim);
    let reads: Vec<[u8; 8]> = m.reads().iter().map(Setup::bytes).collect();
    assert!(reads.contains(&[0xA1, 0x85, 0x00, 0x00, 0x03, 0x33, 0x22, 0x00]), "{reads:02X?}");
    assert_eq!(value(&dev, "gain"), json!(40.0));
    assert_eq!(value(&dev, "mute"), json!(false));
    assert_eq!(value(&dev, "clipguard"), json!(true));
    assert_eq!(value(&dev, "headphones"), json!(-12.0));
    assert_eq!(value(&dev, "mix"), json!(25.0));
    assert_eq!(value(&dev, "dial"), json!("Gain"));
    assert_eq!(value(&dev, "ring_muted"), json!("#ff0000"));
    assert_eq!(value(&dev, "ring_normal"), json!("#0080ff"));
    assert_eq!(value(&dev, "ring_clipguard"), json!("#ffa000"));
    assert_eq!(value(&dev, "low_impedance"), json!(false));
    assert_eq!(dev.info().firmware.as_deref(), Some("1.3.5"));
    assert!(m.writes().is_empty(), "nothing is written when a device opens");
}

#[test]
fn golden_2_sets_the_wave_xlr_gain() {
    let m = wave_xlr();
    let mut dev = open(Model::WaveXlr, &m);
    m.clear();
    dev.set_option("gain", &json!(45.5)).unwrap();
    let w = m.writes();
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].0.bytes(), [0x21, 0x05, 0x00, 0x00, 0x03, 0x33, 0x22, 0x00]);
    let mut want = P1;
    want[0] = 0x80;
    want[1] = 0x2D;
    assert_eq!(w[0].1, want);
    // Read fresh before, read back after (section 7.3).
    let log = m.log();
    assert!(matches!(log.first(), Some(Sent::Read(s)) if s.value == 0));
    assert!(matches!(log.last(), Some(Sent::Read(s)) if s.value == 0));
}

#[test]
fn golden_3_sets_the_normal_ring_colour_in_all_three_copies() {
    let m = wave_xlr();
    let mut dev = open(Model::WaveXlr, &m);
    m.clear();
    dev.set_option("ring_normal", &json!("#00ff00")).unwrap();
    let w = m.writes();
    assert_eq!(w[0].0.bytes(), [0x21, 0x05, 0x00, 0x00, 0x03, 0x33, 0x22, 0x00]);
    let mut want = P1;
    want[18..27].copy_from_slice(&[0x00, 0xFF, 0x00, 0x00, 0xFF, 0x00, 0x00, 0xFF, 0x00]);
    assert_eq!(w[0].1, want);
}

#[test]
fn golden_4_reads_the_wave3_config() {
    let m = wave3();
    let dev = open(Model::Wave3, &m);
    let reads: Vec<[u8; 8]> = m.reads().iter().map(Setup::bytes).collect();
    assert!(reads.contains(&[0xA1, 0x85, 0x00, 0x00, 0x03, 0x33, 0x10, 0x00]));
    assert_eq!(value(&dev, "gain"), json!(20.0));
    assert_eq!(value(&dev, "mute"), json!(false));
    assert_eq!(value(&dev, "clipguard"), json!(true));
    assert_eq!(value(&dev, "headphones"), json!(-6.5));
    assert_eq!(value(&dev, "headphones_muted"), json!(false));
    assert_eq!(value(&dev, "mix"), json!(50.0));
    assert_eq!(value(&dev, "dial"), json!("Gain"));
    assert_eq!(dev.info().firmware.as_deref(), Some("1.2.4"));
}

#[test]
fn golden_5_mutes_the_wave3() {
    let m = wave3();
    let mut dev = open(Model::Wave3, &m);
    m.clear();
    dev.set_option("mute", &json!(true)).unwrap();
    let w = m.writes();
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].0.bytes(), [0x21, 0x05, 0x00, 0x00, 0x03, 0x33, 0x10, 0x00]);
    let mut want = P4;
    want[4] = 0x01;
    assert_eq!(w[0].1, want);
}

#[test]
fn golden_6_reads_the_wave3_gain_from_feature_unit_6() {
    assert_eq!(wire::wave3_gain_read().bytes(), [0xA1, 0x81, 0x00, 0x02, 0x03, 0x06, 0x02, 0x00]);
    let m = wave3();
    m.state().memory.insert((0x0200, 0x0603), vec![0x00, 0x14]);
    // The block's word says something else (the dial is elsewhere): the feature
    // unit is the gain.
    let mut block = P4;
    block[0..2].copy_from_slice(&[0x00, 0x05]);
    block[12] = 2;
    m.state().memory.insert((0x0000, 0x3303), block.to_vec());
    let dev = open(Model::Wave3, &m);
    assert_eq!(value(&dev, "gain"), json!(20.0));
}

#[test]
fn golden_7_reads_the_neo_block_without_claiming_anything() {
    let m = neo();
    let dev = open_with(Model::Neo, &m, FAST);
    assert!(!m.log().contains(&Sent::Claim), "the Neo claims nothing");
    assert_eq!(m.reads()[0].bytes(), [0xA0, 0x85, 0x00, 0x00, 0x00, 0x33, 0x13, 0x00]);
    assert_eq!(value(&dev, "gain"), json!(12.0));
    assert_eq!(value(&dev, "headphones"), json!(-18.0));
    assert_eq!(value(&dev, "light_live"), json!(50.0));
    assert_eq!(value(&dev, "light_muted"), json!(50.0));
}

#[test]
fn golden_8_sets_both_neo_lights_to_a_quarter() {
    let m = neo();
    let mut dev = open(Model::Neo, &m);
    m.clear();
    dev.set_option("light_live", &json!(25)).unwrap();
    dev.set_option("light_muted", &json!(25)).unwrap();
    let w = m.writes();
    assert_eq!(w.len(), 2);
    assert!(w.iter().all(|(s, _)| s.bytes() == [0x20, 0x05, 0x00, 0x00, 0x00, 0x33, 0x13, 0x00]));
    let mut want = P7;
    want[16] = 0x40;
    want[17] = 0x40;
    assert_eq!(w[1].1, want);
}

#[test]
fn golden_9_reads_the_xlr_mk2_settings() {
    let m = mk2(Model::XlrMk2, 2, FW_1015);
    let dev = open(Model::XlrMk2, &m);
    let reads: Vec<[u8; 8]> = m.reads().iter().map(Setup::bytes).collect();
    assert!(reads.contains(&[0xC1, 0x01, 0x04, 0x00, 0x03, 0x02, 0x26, 0x00]));
    let want = [
        ("gain", json!(35.0)),
        ("mute", json!(false)),
        ("low_cut", json!(false)),
        ("clipguard", json!(true)),
        ("gain_lock", json!(false)),
        ("voice_tune", json!(false)),
        ("voice_tune_strength", json!(50.0)),
        ("expander", json!(false)),
        ("compressor", json!(false)),
        // The factory values of section 4.7.
        ("expander_threshold", json!(-44.0)),
        ("expander_ratio", json!(2.0)),
        ("expander_attack", json!(10.0)),
        ("expander_release", json!(200.0)),
        ("expander_range", json!(24.0)),
        ("compressor_threshold", json!(-12.0)),
        ("compressor_ratio", json!(4.0)),
        ("compressor_attack", json!(10.0)),
        ("compressor_release", json!(100.0)),
        ("compressor_make_up_gain", json!(6.0)),
        ("eq", json!(false)),
        ("eq1_on", json!(true)),
        ("eq1_type", json!("High-pass")),
        ("eq1_freq", json!(80.0)),
        ("eq1_q", json!(0.5)),
        ("eq2_on", json!(false)),
        ("eq2_type", json!("Bell")),
        ("eq2_gain", json!(3.0)),
        ("eq2_freq", json!(1000.0)),
        ("eq2_q", json!(1.0)),
        ("eq3_gain", json!(-2.0)),
        ("eq3_freq", json!(3000.0)),
        ("eq3_q", json!(1.98)),
        ("eq4_type", json!("High shelf")),
        ("eq4_gain", json!(2.0)),
        ("eq4_freq", json!(10000.0)),
        ("eq4_q", json!(0.81)),
    ];
    for (key, v) in want {
        assert_eq!(value(&dev, key), v, "{key}");
    }
}

#[test]
fn golden_10_mutes_the_xlr_mk2() {
    let m = mk2(Model::XlrMk2, 2, FW_1015);
    let mut dev = open(Model::XlrMk2, &m);
    m.clear();
    dev.set_option("mute", &json!(true)).unwrap();
    let w = m.writes();
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].0.bytes(), [0x41, 0x01, 0x04, 0x00, 0x03, 0x02, 0x26, 0x00]);
    let mut want = P9;
    want[1] = 0x09;
    assert_eq!(w[0].1, want);
}

fn clipguard_write(fw: Firmware, byte2: u8, on: bool) -> u8 {
    let m = mk2(Model::XlrMk2, 2, fw);
    let mut block = P9;
    block[2] = byte2;
    m.state().memory.insert((0x0004, 0x0203), block.to_vec());
    let mut dev = open(Model::XlrMk2, &m);
    m.clear();
    dev.set_option("clipguard", &json!(on)).unwrap();
    let w = m.writes();
    assert_eq!(w.len(), 1, "{fw} {byte2:02X} {on}");
    let mut want = block;
    want[2] = w[0].1[2];
    assert_eq!(w[0].1, want, "only byte 2 changes");
    w[0].1[2]
}

#[test]
fn golden_11_mk2_clipguard_by_firmware() {
    assert_eq!(clipguard_write(FW_1014, 0x00, false), 0x04);
    assert_eq!(clipguard_write(FW_1015, 0x00, false), 0x10);
    // On again: bits 3 and 4 clear (and bit 2 before 1.0.15); the equaliser bit
    // and, from 1.0.15, the gain lock stay.
    assert_eq!(clipguard_write(FW_1015, 0x1D, true), 0x05);
    assert_eq!(clipguard_write(FW_1014, 0x1D, true), 0x01);
    // Off from 1.0.15 leaves the other mode (bit 3) clear.
    assert_eq!(clipguard_write(FW_1015, 0x05, false), 0x15);
}

#[test]
fn golden_12_mk2_headphones() {
    let m = mk2(Model::XlrMk2, 2, FW_1015);
    let mut dev = open(Model::XlrMk2, &m);
    let reads: Vec<[u8; 8]> = m.reads().iter().map(Setup::bytes).collect();
    assert!(reads.contains(&[0xC1, 0x01, 0x05, 0x00, 0x03, 0x02, 0x02, 0x00]));
    assert_eq!(value(&dev, "headphones"), json!(-12.0));
    assert_eq!(value(&dev, "low_impedance"), json!(true));
    // Which value is the stronger output is open: it isn't recommended to anyone's
    // low-impedance headphones.
    let o = dev.options().into_iter().find(|o| o.key == "low_impedance").unwrap();
    assert!(!o.label.contains("impedance") && o.help.contains("isn't confirmed"), "{o:?}");
    m.clear();
    dev.set_option("headphones", &json!(-20)).unwrap();
    let w = m.writes();
    assert_eq!(w[0].0.bytes(), [0x41, 0x01, 0x05, 0x00, 0x03, 0x02, 0x02, 0x00]);
    assert_eq!(w[0].1, [0x50, 0x02]);
}

#[test]
fn golden_13_mk2_identity_gives_the_firmware() {
    let m = mk2(Model::XlrMk2, 2, FW_1015);
    let dev = open(Model::XlrMk2, &m);
    let reads: Vec<[u8; 8]> = m.reads().iter().map(Setup::bytes).collect();
    assert!(reads.contains(&[0xC1, 0x01, 0x00, 0x00, 0x03, 0x02, 0x75, 0x00]));
    assert_eq!(dev.info().firmware.as_deref(), Some("1.0.15"));
}

#[test]
fn golden_14_dock_mk2_bank_probe() {
    let m = mk2(Model::DockMk2, 2, FW_1015);
    let dev = open(Model::DockMk2, &m);
    let reads: Vec<[u8; 8]> = m.reads().iter().map(Setup::bytes).collect();
    assert_eq!(reads[0], [0xC1, 0x01, 0x04, 0x00, 0x03, 0x01, 0x26, 0x00]);
    assert_eq!(reads[1], [0xC1, 0x01, 0x04, 0x00, 0x03, 0x02, 0x26, 0x00]);
    assert_eq!(reads[2], [0xC1, 0x01, 0x05, 0x00, 0x03, 0x02, 0x02, 0x00]);
    assert_eq!(reads[3], [0xC1, 0x01, 0x01, 0x00, 0x03, 0x02, 0x06, 0x00]);
    assert_eq!(dev.wire.gate.bank(), Some(2));
    assert!(m.writes().is_empty(), "the probe writes nothing");
    assert_eq!(value(&dev, "gain"), json!(35.0));
}

#[test]
fn golden_15_pro_settings() {
    let m = pro(FW_1014);
    let dev = open(Model::Pro, &m);
    let reads: Vec<[u8; 8]> = m.reads().iter().map(Setup::bytes).collect();
    assert!(reads.contains(&[0xC1, 0x01, 0x04, 0x00, 0x03, 0x01, 0x50, 0x00]));
    assert_eq!(value(&dev, "xlr2_gain"), json!(42.0));
    assert_eq!(value(&dev, "xlr1_gain"), json!(30.0));
    assert_eq!(value(&dev, "line_in_gain"), json!(10.0));
    assert_eq!(value(&dev, "usb_aux"), json!(-10.0));
    assert_eq!(value(&dev, "headphones_1"), json!(-12.0));
    assert_eq!(value(&dev, "headphones_2"), json!(-20.0));
    assert_eq!(value(&dev, "line_out"), json!(-4.0));
}

// ── Section 11: never sent ──────────────────────────────────────────────────

fn gate(model: Model, fw: Option<Firmware>) -> Gate {
    let mut g = Gate::new(model, Instant::now());
    g.set_firmware(fw);
    if model == Model::DockMk2 {
        g.set_bank(2);
    }
    g
}

fn setup(request_type: u8, request: u8, value: u16, index: u16, length: u16) -> Setup {
    Setup { request_type, request, value, index, length }
}

const ALL_FW: [Option<Firmware>; 4] = [None, Some(FW_1014), Some(FW_1015), Some(Firmware(0, 2, 3))];

#[test]
fn row_1_the_wave_xlr_save_never_goes_out() {
    let g = gate(Model::WaveXlr, None);
    assert!(g.check_write(&setup(0x21, 0x05, 0x0002, 0x3303, 34), &P1, &[]).is_err());
    assert!(g.check_write(&setup(0x22, 0x05, 0x0002, 0x3300, 34), &P1, &[]).is_err());
}

#[test]
fn row_2_class_writes_with_another_value_never_go_out() {
    for model in [Model::Wave1, Model::Wave3, Model::WaveXlr, Model::XlrDock, Model::Neo] {
        let g = gate(model, None);
        for w in g.writes() {
            for value in 1..=0x00FF {
                let s = Setup { value, ..w };
                assert!(g.check_write(&s, &vec![0; usize::from(s.length)], &[]).is_err(), "{model:?} {s}");
            }
        }
    }
}

#[test]
fn row_3_other_blocks_of_class_models_never_go_out() {
    for model in [Model::Wave1, Model::Wave3, Model::WaveXlr, Model::XlrDock] {
        let g = gate(model, None);
        for value in 0..=0x00FF {
            if value == 0x0000 || value == 0x000A {
                continue;
            }
            for length in [8, 10, 16, 34, 51, 64] {
                assert!(g.check_read(&setup(0xA1, 0x85, value, 0x3303, length)).is_err(), "{model:?} {value:04X}");
            }
        }
    }
    let g = gate(Model::Neo, None);
    for value in 1..=0x000F {
        assert!(g.check_read(&setup(0xA0, 0x85, value, 0x3300, 19)).is_err());
    }
    // The Neo always with length 19 (16 works on the device, Candela doesn't use it).
    assert!(g.check_read(&setup(0xA0, 0x85, 0, 0x3300, 16)).is_err());
    // Block 0001 is allowed by the description but Candela doesn't read it.
    assert!(gate(Model::Wave3, None).check_read(&setup(0xA1, 0x85, 0x0001, 0x3303, 8)).is_err());
}

#[test]
fn row_4_vendor_requests_never_go_to_class_models() {
    for model in [Model::Wave1, Model::Wave3, Model::WaveXlr, Model::XlrDock] {
        let g = gate(model, None);
        for (rt, request) in [(0xC1, 0x01), (0x41, 0x01), (0xC0, 0x00), (0xC1, 0x00)] {
            for value in [0x0000, 0x0001, 0x0004, 0x0005, 0x0016] {
                for index in [0x0003, 0x0103, 0x0203] {
                    let s = setup(rt, request, value, index, 38);
                    if rt & 0x80 != 0 {
                        assert!(g.check_read(&s).is_err(), "{model:?} {s}");
                    } else {
                        assert!(g.check_write(&s, &[0; 38], &[]).is_err(), "{model:?} {s}");
                    }
                }
            }
        }
        assert!(g.reads().iter().chain(g.writes().iter()).all(|s| s.request_type & 0x60 != 0x40));
    }
}

#[test]
fn rows_5_and_6_the_neo_chips_memory_and_flash_save_never_go_out() {
    let g = gate(Model::Neo, None);
    for address in [0xC1EB, 0xC1EC, 0xC231, 0xC249, 0xC24A, 0xC224, 0xC234] {
        assert!(g.check_read(&setup(0xC0, 0x25, 0x0000, address, 1)).is_err());
        assert!(g.check_write(&setup(0x40, 0x24, 0x0000, address, 1), &[1], &[]).is_err());
    }
}

#[test]
fn rows_7_to_10_mk2_and_pro_blocks_outside_the_list_never_go_out() {
    for model in [Model::Wave3Mk2, Model::XlrMk2, Model::DockMk2, Model::Pro] {
        let g = gate(model, Some(FW_1015));
        let bank = g.bank().unwrap();
        let index = wire::bank_index(bank);
        let readable: &[u16] = match model {
            Model::Pro => &[0x0000, 0x0004, 0x0005],
            Model::XlrMk2 => &[0x0000, 0x0001, 0x0002, 0x0004, 0x0005, 0x0006],
            _ => &[0x0000, 0x0001, 0x0004, 0x0005],
        };
        let writable: &[u16] = match model {
            Model::Pro => &[0x0004, 0x0005],
            _ => &[0x0001, 0x0004, 0x0005],
        };
        for value in 0..=0x00FF {
            for length in [2, 6, 8, 12, 17, 21, 38, 51, 61, 80, 117] {
                let r = setup(0xC1, 0x01, value, index, length);
                if !readable.contains(&value) {
                    assert!(g.check_read(&r).is_err(), "{model:?} {r}");
                }
                let w = setup(0x41, 0x01, value, index, length);
                if !writable.contains(&value) {
                    assert!(g.check_write(&w, &vec![0; usize::from(length)], &[]).is_err(), "{model:?} {w}");
                }
            }
        }
    }
    // The Pro's commit, exactly as Elgato's software sends it.
    let mut commit = vec![0u8; 12];
    commit[0] = 0x04;
    let pro = gate(Model::Pro, Some(FW_1014));
    assert!(pro.check_write(&setup(0x41, 0x01, 0x0003, 0x0103, 12), &commit, &[]).is_err());
    // The MK.2 LED block at both lengths.
    for length in [51, 61] {
        let g = gate(Model::XlrMk2, Some(FW_1015));
        let leds = setup(0x41, 0x01, 0x0016, 0x0203, length);
        assert!(g.check_write(&leds, &vec![0; usize::from(length)], &[]).is_err());
        assert!(g.check_read(&setup(0xC1, 0x01, 0x0016, 0x0203, length)).is_err());
    }
    // The bank question of section 3.1 (request 00) isn't asked either.
    assert!(gate(Model::XlrMk2, None).check_read(&setup(0xC1, 0x00, 0x0000, 0x0003, 2)).is_err());
}

#[test]
fn row_11_no_alternate_setting_is_ever_selected() {
    for model in Model::ALL {
        let g = gate(model, Some(FW_1015));
        assert!(g.check_write(&setup(0x01, 0x0B, 0x0001, 0x0003, 0), &[], &[]).is_err());
    }
    let source = include_str!("usb.rs");
    for call in ["set_alt_setting", "set_configuration"] {
        assert!(!source.contains(&format!(".{call}(")), "{call}");
    }
}

/// What the gate says to a write of block `blk` that changes the bits `mask` of
/// byte `at` (and claims them as the setting's), from a block as read; one answer
/// per write form of that block.
fn flip(g: &mut Gate, blk: u16, at: usize, mask: u8) -> Vec<Result<(), String>> {
    let mut out = Vec::new();
    for w in g.writes() {
        let n = usize::from(w.length);
        if w.value != blk || at >= n {
            continue;
        }
        let read = Setup {
            request_type: w.request_type | 0x80,
            request: if w.request == 0x05 { 0x85 } else { 0x01 },
            ..w
        };
        let block = vec![0u8; n];
        g.note_read(&read, &block);
        let mut data = block.clone();
        data[at] ^= mask;
        out.push(g.check_write(&w, &data, &[(at, mask)]));
    }
    out
}

#[test]
fn row_12_phantom_power_is_never_switched() {
    // Byte 6 of the Wave XLR and the XLR Dock.
    for model in [Model::WaveXlr, Model::XlrDock] {
        let mut g = gate(model, None);
        let r = flip(&mut g, wire::block::ZERO, 6, 0x01);
        assert!(!r.is_empty() && r.iter().all(Result::is_err), "{model:?}");
    }
    // Flag bit 1 of the XLR MK.2, the Dock MK.2 and both of the Pro's inputs.
    for fw in ALL_FW {
        for model in [Model::XlrMk2, Model::DockMk2] {
            let mut g = gate(model, fw);
            let r = flip(&mut g, wire::block::SETTINGS, 1, 0x02);
            assert!(!r.is_empty() && r.iter().all(Result::is_err), "{model:?} {fw:?}");
        }
        for at in [1, 39] {
            let mut g = gate(Model::Pro, fw);
            let w = wire::vendor_write(1, wire::block::SETTINGS, 80);
            g.note_read(&wire::vendor_read(1, wire::block::SETTINGS, 80), &[0; 80]);
            let mut data = vec![0u8; 80];
            data[at] = 0x02;
            assert!(g.check_write(&w, &data, &[(at, 0x02)]).is_err());
        }
    }
    // No setting of any model touches those bits.
    for model in Model::ALL {
        for fw in ALL_FW {
            for f in fields(model, fw) {
                for (at, mask) in f.spans() {
                    let phantom = match (model, f.block) {
                        (Model::WaveXlr | Model::XlrDock, wire::block::ZERO) => at == 6,
                        (Model::XlrMk2 | Model::DockMk2, wire::block::SETTINGS) => at == 1 && mask & 0x02 != 0,
                        (Model::Pro, wire::block::SETTINGS) => (at == 1 || at == 39) && mask & 0x02 != 0,
                        _ => false,
                    };
                    assert!(!phantom, "{model:?} {}", f.key);
                }
            }
        }
    }
}

#[test]
fn row_13_update_mode_ids_and_interface_4_are_never_opened() {
    for pid in UPDATE_MODE {
        assert_eq!(opened(VID, pid), None);
        assert!(SUPPORTED.iter().all(|s| s.pid != Some(pid)));
    }
    // Ids one source gives but nobody confirms, and the Stream Decks nearby.
    for pid in [0x007C, 0x0088, 0x00A2, 0x008F, 0x0084, 0x00C6, 0x00AC] {
        assert_eq!(opened(VID, pid), None, "{pid:04X}");
    }
    assert_eq!(opened(0x1234, 0x007D), None);
    // Every request names interface 3, or the device (the Neo).
    for model in Model::ALL {
        let mut g = gate(model, Some(FW_1015));
        if model == Model::DockMk2 {
            g = Gate::new(model, Instant::now());
        }
        for s in g.reads().iter().chain(g.writes().iter()) {
            let device = s.request_type & 0x1F == 0;
            assert!(if device { s.index & 0xFF == 0x00 } else { s.index & 0xFF == 0x03 }, "{model:?} {s}");
        }
    }
}

#[test]
fn rows_14_and_15_no_reset_no_detach_only_interface_3() {
    let source = include_str!("usb.rs");
    let code: String = source.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    for call in ["reset", "detach"] {
        assert!(!code.contains(call), "{call}");
    }
    assert!(code.contains("const INTERFACE: u8 = 3;"));
    assert_eq!(code.matches("claim_interface(").count(), 1);
    assert!(code.contains("claim_interface(INTERFACE)"));
}

#[test]
fn row_16_unknown_and_kept_bytes_never_change() {
    let rows: [(Model, &[usize]); 3] = [
        (Model::Wave3, &[2, 3, 6, 13, 14, 15]),
        (Model::Wave1, &[2, 3, 6, 13, 14, 15]),
        (Model::WaveXlr, &[2, 3, 7, 8, 11, 27, 28, 32]),
    ];
    for (model, bytes) in rows {
        for &at in bytes {
            let mut g = gate(model, None);
            let r = flip(&mut g, wire::block::ZERO, at, 0xFF);
            assert!(!r.is_empty() && r.iter().all(Result::is_err), "{model:?} byte {at}");
        }
    }
    for fw in ALL_FW {
        for model in [Model::Wave3Mk2, Model::XlrMk2, Model::DockMk2, Model::Pro] {
            // MK.2 flag bits 2–3.
            let mut g = gate(model, fw);
            let r = flip(&mut g, wire::block::SETTINGS, 1, 0x0C);
            assert!(!r.is_empty() && r.iter().all(Result::is_err), "{model:?}");
            // Band flag bits 4–5, in all four bands.
            for at in [18, 23, 28, 33] {
                let mut g = gate(model, fw);
                let r = flip(&mut g, wire::block::SETTINGS, at, 0x30);
                assert!(!r.is_empty() && r.iter().all(Result::is_err), "{model:?} {at}");
            }
        }
    }
    // And no setting claims them.
    for model in Model::ALL {
        for fw in ALL_FW {
            for f in fields(model, fw) {
                for (at, mask) in f.spans() {
                    let g = gate(model, fw);
                    assert_eq!(mask & g.forbidden(f.block, at), 0, "{model:?} {fw:?} {} byte {at}", f.key);
                }
            }
        }
    }
}

#[test]
fn row_17_mk2_clipguard_needs_the_firmware() {
    for model in [Model::Wave3Mk2, Model::XlrMk2, Model::DockMk2] {
        assert!(fields(model, None).iter().all(|f| f.key != "clipguard" && f.key != "gain_lock"));
        let mut g = gate(model, None);
        for mask in [0x04, 0x08, 0x10] {
            let r = flip(&mut g, wire::block::SETTINGS, 2, mask);
            assert!(!r.is_empty() && r.iter().all(Result::is_err), "{model:?} {mask:02X}");
        }
        // A device whose identity doesn't answer offers no ClipGuard.
        let m = mk2(model, if model == Model::XlrMk2 { 2 } else { 1 }, FW_1015);
        m.state().memory.retain(|(v, _), _| *v != 0x0000);
        let dev = open(model, &m);
        assert!(has(&dev, "gain") && !has(&dev, "clipguard"), "{model:?}");
    }
}

// ── Nothing else goes out ───────────────────────────────────────────────────

/// Section 6's requests for a model, written out again here so the test doesn't
/// lean on the gate's own list.
fn section_6(model: Model, bank: u8) -> Vec<[u8; 8]> {
    let b = bank;
    match model {
        Model::WaveXlr => vec![
            [0xA1, 0x85, 0x00, 0x00, 0x03, 0x33, 0x22, 0x00],
            [0x21, 0x05, 0x00, 0x00, 0x03, 0x33, 0x22, 0x00],
            [0xA1, 0x85, 0x0A, 0x00, 0x03, 0x33, 0x33, 0x00],
        ],
        Model::XlrDock => vec![
            [0xA1, 0x85, 0x00, 0x00, 0x03, 0x33, 0x40, 0x00],
            [0x21, 0x05, 0x00, 0x00, 0x03, 0x33, 0x40, 0x00],
            [0x21, 0x05, 0x00, 0x00, 0x03, 0x33, 0x22, 0x00],
        ],
        Model::Wave3 => vec![
            [0xA1, 0x85, 0x00, 0x00, 0x03, 0x33, 0x10, 0x00],
            [0x21, 0x05, 0x00, 0x00, 0x03, 0x33, 0x10, 0x00],
            [0xA1, 0x85, 0x0A, 0x00, 0x03, 0x33, 0x40, 0x00],
            [0xA1, 0x81, 0x00, 0x02, 0x03, 0x06, 0x02, 0x00],
        ],
        Model::Wave1 => vec![
            [0xA1, 0x85, 0x00, 0x00, 0x03, 0x33, 0x10, 0x00],
            [0x21, 0x05, 0x00, 0x00, 0x03, 0x33, 0x10, 0x00],
        ],
        Model::Neo => vec![
            [0xA0, 0x85, 0x00, 0x00, 0x00, 0x33, 0x13, 0x00],
            [0x20, 0x05, 0x00, 0x00, 0x00, 0x33, 0x13, 0x00],
        ],
        Model::Pro => vec![
            [0xC1, 0x01, 0x00, 0x00, 0x03, 0x01, 0x75, 0x00],
            [0xC1, 0x01, 0x04, 0x00, 0x03, 0x01, 0x50, 0x00],
            [0x41, 0x01, 0x04, 0x00, 0x03, 0x01, 0x50, 0x00],
            [0xC1, 0x01, 0x05, 0x00, 0x03, 0x01, 0x08, 0x00],
            [0x41, 0x01, 0x05, 0x00, 0x03, 0x01, 0x08, 0x00],
        ],
        _ => {
            let mut v = vec![
                [0xC1, 0x01, 0x00, 0x00, 0x03, b, 0x75, 0x00],
                [0xC1, 0x01, 0x04, 0x00, 0x03, b, 0x26, 0x00],
                [0x41, 0x01, 0x04, 0x00, 0x03, b, 0x26, 0x00],
                [0xC1, 0x01, 0x05, 0x00, 0x03, b, 0x02, 0x00],
                [0x41, 0x01, 0x05, 0x00, 0x03, b, 0x02, 0x00],
                [0xC1, 0x01, 0x01, 0x00, 0x03, b, 0x06, 0x00],
                [0x41, 0x01, 0x01, 0x00, 0x03, b, 0x06, 0x00],
            ];
            if model == Model::XlrMk2 {
                v.push([0xC1, 0x01, 0x02, 0x00, 0x03, 0x02, 0x15, 0x00]);
                v.push([0xC1, 0x01, 0x06, 0x00, 0x03, 0x02, 0x11, 0x00]);
            }
            if model == Model::DockMk2 {
                // The probe's reads at the other bank.
                v.push([0xC1, 0x01, 0x04, 0x00, 0x03, 0x01, 0x26, 0x00]);
                v.push([0xC1, 0x01, 0x05, 0x00, 0x03, 0x01, 0x02, 0x00]);
                v.push([0xC1, 0x01, 0x01, 0x00, 0x03, 0x01, 0x06, 0x00]);
            }
            v
        }
    }
}

/// A different value for an option.
fn another(o: &candela_core::DeviceOption) -> Value {
    match &o.kind {
        OptionKind::Number { min, max, step, .. } => {
            let mid = ((min + max) / 2.0 / step).round() * step;
            if o.value.as_f64() == Some(mid) { json!(*max) } else { json!(mid) }
        }
        OptionKind::Bool => json!(!o.value.as_bool().unwrap_or(false)),
        OptionKind::Choice { options } => {
            json!(options.iter().find(|c| Some(c.as_str()) != o.value.as_str()).cloned().unwrap_or_default())
        }
        OptionKind::Color => json!(if o.value == json!("#123456") { "#654321" } else { "#123456" }),
    }
}

fn sessions() -> Vec<(Model, Mock, u8)> {
    vec![
        (Model::WaveXlr, wave_xlr(), 0),
        (Model::XlrDock, dock(64), 0),
        (Model::XlrDock, dock(34), 0),
        (Model::Wave3, wave3(), 0),
        (Model::Wave1, wave1(), 0),
        (Model::Neo, neo(), 0),
        (Model::XlrMk2, mk2(Model::XlrMk2, 2, FW_1015), 2),
        (Model::XlrMk2, mk2(Model::XlrMk2, 2, FW_1014), 2),
        (Model::DockMk2, mk2(Model::DockMk2, 2, FW_1015), 2),
        (Model::DockMk2, mk2(Model::DockMk2, 1, Firmware(1, 0, 0)), 1),
        (Model::Wave3Mk2, mk2(Model::Wave3Mk2, 1, Firmware(0, 2, 3)), 1),
        (Model::Pro, pro(FW_1014), 1),
        (Model::Pro, pro(FW_1015), 1),
    ]
}

#[test]
fn nothing_but_section_6_goes_out_and_writes_change_only_their_setting() {
    for (model, m, bank) in sessions() {
        let mut dev = open(model, &m);
        dev.refresh().unwrap();
        let options = dev.options();
        assert!(!options.is_empty(), "{model:?}");
        let fw = dev.firmware;
        for o in options {
            let f = fields(model, fw).into_iter().find(|f| f.key == o.key).unwrap();
            let index = match model.form() {
                Form::ClassInterface => 0x3303,
                Form::ClassDevice => 0x3300,
                Form::Vendor => wire::bank_index(bank),
            };
            let before = m.memory(f.block, index);
            let start = m.log().len();
            let v = another(&o);
            dev.set_option(&o.key, &v).unwrap_or_else(|e| panic!("{model:?} {}: {e}", o.key));
            dev.keepalive().unwrap();
            let writes: Vec<Vec<u8>> = m.log()[start..]
                .iter()
                .filter_map(|s| match s {
                    Sent::Write(_, data) => Some(data.clone()),
                    _ => None,
                })
                .collect();
            assert_eq!(writes.len(), 1, "{model:?} {}: one write per change", o.key);
            let spans = f.spans();
            for (at, (new, old)) in writes[0].iter().zip(&before).enumerate() {
                let allowed = spans.iter().filter(|(i, _)| *i == at).fold(0, |a, (_, b)| a | b);
                assert_eq!((new ^ old) & !allowed, 0, "{model:?} {} byte {at}", o.key);
            }
        }
        dev.sensor_readings();
        dev.stop().unwrap();
        let allowed = section_6(model, bank);
        for s in m.log() {
            match s {
                Sent::Read(r) | Sent::Write(r, _) => {
                    assert!(allowed.contains(&r.bytes()), "{model:?}: {r} is not in section 6");
                }
                Sent::Claim | Sent::Release => assert!(model.claims_interface(), "{model:?}"),
            }
        }
    }
}

// ── Sequences and timing (sections 7 and 8) ─────────────────────────────────

#[test]
fn limits_of_section_8() {
    assert_eq!(Timing::REAL.settle, Duration::from_secs(1));
    assert_eq!(Timing::REAL.quiet, Duration::from_secs(1));
    assert!(Timing::REAL.min_meters >= Duration::from_millis(100), "meters at most ten times a second");
    assert!(Timing::REAL.min_refresh <= Duration::from_millis(500), "a page polls every 500 ms");
    assert_eq!(MAX_TIMEOUTS, 3);
    #[cfg(target_os = "linux")]
    {
        let source = include_str!("usb.rs");
        assert!(source.contains("const TIMEOUT: Duration = Duration::from_millis(1000);"));
        assert!(source.contains("const GUARD: Duration = Duration::from_secs(3);"));
    }
}

#[test]
fn nothing_is_written_in_the_first_second() {
    let m = wave_xlr();
    let timing = Timing { settle: Duration::from_millis(150), ..FAST };
    let mut dev = open_with(Model::WaveXlr, &m, timing);
    // The service puts back a plain option at open: it waits.
    dev.set_option("gain", &json!(30)).unwrap();
    dev.keepalive().unwrap();
    assert!(m.writes().is_empty());
    assert_eq!(value(&dev, "gain"), json!(30.0), "shown as set meanwhile");
    // The gate refuses a write so soon too.
    let w = wire::class_write(34);
    assert!(dev.wire.gate.check_write(&w, &P1, &[]).is_err());
    std::thread::sleep(Duration::from_millis(200));
    dev.keepalive().unwrap();
    let w = m.writes();
    assert_eq!(w.len(), 1);
    assert_eq!(&w[0].1[0..2], &[0x00, 0x1E]);
}

#[test]
fn putting_back_never_raises_the_headphones_or_opens_the_microphone() {
    // On the device since: headphones at -12 dB, the microphone muted.
    let m = wave_xlr();
    let mut muted = P1;
    muted[4] = 1;
    m.state().memory.insert((0, 0x3303), muted.to_vec());
    let mut dev = open(Model::WaveXlr, &m);
    dev.set_option("headphones", &json!(-6)).unwrap();
    dev.set_option("mute", &json!(false)).unwrap();
    dev.keepalive().unwrap();
    assert!(m.writes().is_empty());
    assert_eq!(value(&dev, "headphones"), json!(-12.0));
    assert_eq!(value(&dev, "mute"), json!(true));
    // Quieter goes back.
    dev.set_option("headphones", &json!(-20)).unwrap();
    assert_eq!(value(&dev, "headphones"), json!(-20.0));
    // Once the device runs, the user's changes all go out.
    dev.start().unwrap();
    dev.set_option("headphones", &json!(-6)).unwrap();
    dev.set_option("mute", &json!(false)).unwrap();
    assert_eq!(value(&dev, "headphones"), json!(-6.0));
    assert_eq!(value(&dev, "mute"), json!(false));
}

#[test]
fn mk2_writes_once_the_value_stood_still_for_a_second() {
    let m = mk2(Model::XlrMk2, 2, FW_1015);
    let timing = Timing { quiet: Duration::from_millis(150), ..FAST };
    let mut dev = open_with(Model::XlrMk2, &m, timing);
    for gain in [36, 38, 40, 42] {
        dev.set_option("gain", &json!(gain)).unwrap();
        dev.keepalive().unwrap();
    }
    assert!(m.writes().is_empty(), "nothing while the slider moves");
    assert_eq!(value(&dev, "gain"), json!(42.0));
    std::thread::sleep(Duration::from_millis(200));
    dev.keepalive().unwrap();
    dev.keepalive().unwrap();
    let w = m.writes();
    assert_eq!(w.len(), 1, "one write, one store");
    assert_eq!(w[0].1[0], 42);
    // Two settings in one block go out in one write.
    m.clear();
    dev.set_option("mute", &json!(true)).unwrap();
    dev.set_option("voice_tune", &json!(true)).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    dev.keepalive().unwrap();
    let w = m.writes();
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].1[1], 0x08 | 0x01 | 0x40);
}

#[test]
fn a_change_not_yet_written_is_dropped_at_stop() {
    let m = mk2(Model::XlrMk2, 2, FW_1015);
    let timing = Timing { quiet: Duration::from_secs(5), ..FAST };
    let mut dev = open_with(Model::XlrMk2, &m, timing);
    dev.set_option("gain", &json!(50)).unwrap();
    m.clear();
    dev.stop().unwrap();
    assert_eq!(m.log(), vec![Sent::Release], "stop writes nothing");
    // Started again, it claims again and still writes nothing.
    m.clear();
    dev.start().unwrap();
    dev.keepalive().unwrap();
    assert_eq!(m.log(), vec![Sent::Claim]);
}

#[test]
fn a_busy_interface_leaves_the_settings_unavailable_until_a_refresh() {
    let m = wave_xlr();
    m.state().claim = Some(Fault::Busy);
    let mut dev = open(Model::WaveXlr, &m);
    assert!(dev.options().is_empty());
    assert!(m.reads().is_empty(), "nothing is read without the claim");
    let notes = dev.capabilities().notes.join(" ");
    assert!(notes.contains("Another program"), "{notes}");
    assert!(dev.set_option("gain", &json!(30)).is_err());
    // Still busy: a refresh is no error and sends nothing.
    assert!(dev.refresh().is_ok());
    assert!(m.reads().is_empty() && m.writes().is_empty());
    // Free again.
    m.state().claim = None;
    dev.refresh().unwrap();
    assert_eq!(value(&dev, "gain"), json!(40.0));
    assert!(m.writes().is_empty());
}

#[test]
fn a_block_that_stalls_or_has_the_wrong_length_is_never_written() {
    let m = mk2(Model::XlrMk2, 2, FW_1015);
    m.state().faults.insert(wire::vendor_read(2, 0x0005, 2), Fault::Stall);
    let mut dev = open(Model::XlrMk2, &m);
    assert!(!has(&dev, "headphones") && has(&dev, "gain"));
    assert!(dev.set_option("headphones", &json!(-20)).is_err());
    // Said plainly; the block's number is in the log only.
    let notes = dev.capabilities().notes;
    assert!(notes.iter().any(|n| n.starts_with("Some settings are unavailable: the device refused")), "{notes:?}");
    assert!(!notes.iter().any(|n| n.contains("0005") || n.contains("block")), "{notes:?}");

    let m = wave3();
    m.state().memory.insert((0x0000, 0x3303), vec![0u8; 12]);
    let mut dev = open(Model::Wave3, &m);
    assert!(!has(&dev, "mute"));
    assert!(dev.set_option("mute", &json!(true)).is_err());
    assert!(m.writes().is_empty());
}

#[test]
fn three_timeouts_in_a_row_and_the_device_is_left_alone() {
    let m = wave_xlr();
    let place = ("9".to_string(), 77);
    let info = device_info(Model::WaveXlr, None, "9-1");
    let mut dev = WaveDevice::open(Model::WaveXlr, info, Box::new(m.clone()), 0x0135, Some(place.clone()), FAST);
    m.state().all_fail = Some(Fault::Timeout);
    let results: Vec<_> = (0..3).map(|_| dev.refresh()).collect();
    assert!(matches!(results.last(), Some(Err(DeviceError::Disconnected))), "{results:?}");
    assert!(given_up(&place));
    assert!(matches!(dev.keepalive(), Err(DeviceError::Disconnected)));
    // A transfer that never came back counts at once.
    let m = neo();
    let place = ("9".to_string(), 78);
    let info = device_info(Model::Neo, None, "9-2");
    let mut dev = WaveDevice::open(Model::Neo, info, Box::new(m.clone()), 0x0350, Some(place.clone()), FAST);
    m.state().all_fail = Some(Fault::Hung);
    assert!(matches!(dev.refresh(), Err(DeviceError::Disconnected)));
    assert!(given_up(&place));
}

#[test]
fn a_change_the_device_did_not_take_is_reported_not_retried() {
    let m = wave_xlr();
    let mut dev = open(Model::WaveXlr, &m);
    m.state().ignore_writes = true;
    m.clear();
    let e = dev.set_option("mute", &json!(true)).unwrap_err();
    assert!(e.to_string().contains("did not take"), "{e}");
    assert_eq!(m.writes().len(), 1);
    dev.keepalive().unwrap();
    assert_eq!(m.writes().len(), 1);
}

#[test]
fn the_xlr_dock_writes_back_as_many_bytes_as_it_read() {
    for n in [34usize, 64] {
        let m = dock(n);
        let mut dev = open(Model::XlrDock, &m);
        assert_eq!(value(&dev, "gain"), json!(30.0));
        assert_eq!(value(&dev, "headphones"), json!(-12.0));
        dev.set_option("gain", &json!(20)).unwrap();
        let w = m.writes();
        assert_eq!(w[0].0, wire::class_write(n as u16));
        assert_eq!(w[0].1.len(), n);
        assert_eq!(&w[0].1[0..2], &[0x00, 0x14]);
        assert!(!has(&dev, "clipguard") && !has(&dev, "mix"), "no ClipGuard or mix in the Dock");
    }
    // Any other length: unavailable.
    let m = dock(40);
    let dev = open(Model::XlrDock, &m);
    assert!(dev.options().is_empty());
}

#[test]
fn the_wave3_checks_a_gain_in_its_feature_unit() {
    let m = wave3();
    let mut dev = open(Model::Wave3, &m);
    dev.set_option("gain", &json!(25.5)).unwrap();
    assert_eq!(m.memory(0x0200, 0x0603), vec![0x80, 0x19]);
    // A firmware that ignores it.
    m.state().mirror_gain = false;
    let e = dev.set_option("gain", &json!(30)).unwrap_err();
    assert!(e.to_string().contains("Gain"), "{e}");
}

#[test]
fn the_wave1_has_a_two_way_dial_and_shows_its_gain_only_on_gain() {
    let m = wave1();
    let mut dev = open(Model::Wave1, &m);
    assert_eq!(value(&dev, "gain"), json!(20.0));
    let dial = dev.options().into_iter().find(|o| o.key == "dial").unwrap();
    assert_eq!(dial.kind, OptionKind::Choice { options: vec!["Gain".into(), "Headphones".into()] });
    for key in ["clipguard", "mix", "headphones_muted"] {
        assert!(!has(&dev, key), "{key} is not confirmed on the Wave:1");
    }
    dev.set_option("dial", &json!("Headphones")).unwrap();
    assert_eq!(value(&dev, "gain"), Value::Null);
}

#[test]
fn the_dials_value_is_never_written_back_as_the_gain() {
    // A Wave:3 with its dial on the headphones: the word at 0–1 (5 dB) is not the
    // gain feature unit 6 reports (20 dB).
    let m = wave3();
    let mut block = P4;
    block[0..2].copy_from_slice(&[0x00, 0x05]);
    block[12] = 2;
    m.state().memory.insert((0x0000, 0x3303), block.to_vec());
    let mut dev = open(Model::Wave3, &m);
    let e = dev.set_option("mute", &json!(true)).unwrap_err();
    assert!(e.to_string().contains("set the dial to the gain first"), "{e}");
    assert!(m.writes().is_empty());
    // Setting the dial to the gain carries the gain feature unit 6 reports.
    dev.set_option("dial", &json!("Gain")).unwrap();
    let w = m.writes();
    assert_eq!(w.len(), 1);
    let mut want = block;
    want[0..2].copy_from_slice(&[0x00, 0x14]);
    want[12] = 1;
    assert_eq!(w[0].1, want);
    // The gain the user sets goes out with the dial elsewhere too.
    m.state().memory.insert((0x0000, 0x3303), block.to_vec());
    m.clear();
    dev.set_option("gain", &json!(22)).unwrap();
    assert_eq!(&m.writes()[0].1[0..2], &[0x00, 0x16]);
    // A word that is the gain goes back as read.
    let mut same = block;
    same[0..2].copy_from_slice(&[0x00, 0x14]);
    m.state().memory.insert((0x0000, 0x3303), same.to_vec());
    m.state().memory.insert((0x0200, 0x0603), vec![0x00, 0x14]);
    m.clear();
    dev.set_option("mute", &json!(true)).unwrap();
    let mut want = same;
    want[4] = 1;
    assert_eq!(m.writes()[0].1, want);

    // The Wave:1 has nothing to compare with: nothing is written while its dial is
    // on the headphones, the dial included.
    let m = wave1();
    let mut block = P4;
    block[12] = 2;
    m.state().memory.insert((0x0000, 0x3303), block.to_vec());
    let mut dev = open(Model::Wave1, &m);
    for (key, v) in [("mute", json!(true)), ("headphones", json!(-20)), ("dial", json!("Gain"))] {
        let e = dev.set_option(key, &v).unwrap_err();
        assert!(e.to_string().contains("once the dial controls the gain"), "{key}: {e}");
    }
    assert!(m.writes().is_empty());
}

#[test]
fn which_settings_are_plain_and_which_on_device() {
    let plain = |dev: &WaveDevice| -> Vec<String> {
        dev.options().into_iter().filter(|o| !o.on_device).map(|o| o.key).collect()
    };
    // Forgotten at power-off: the service puts back what the user set.
    let dev = open(Model::WaveXlr, &wave_xlr());
    assert_eq!(dev.options().iter().filter(|o| o.on_device).count(), 0);
    let dev = open(Model::XlrDock, &dock(64));
    assert_eq!(dev.options().iter().filter(|o| o.on_device).count(), 0);
    // Only the Neo's lights are plain on the Neo.
    let dev = open(Model::Neo, &neo());
    assert_eq!(plain(&dev), ["light_live", "light_muted"]);
    for (model, m) in [
        (Model::Wave3, wave3()),
        (Model::Wave1, wave1()),
        (Model::XlrMk2, mk2(Model::XlrMk2, 2, FW_1015)),
        (Model::Pro, pro(FW_1014)),
    ] {
        let dev = open(model, &m);
        assert!(plain(&dev).is_empty(), "{model:?}");
    }
    // Groups: the lights in Lighting, the rest in audio.
    let dev = open(Model::WaveXlr, &wave_xlr());
    for o in dev.options() {
        let lighting = o.key.starts_with("ring_");
        assert_eq!(o.group.as_deref(), Some(if lighting { "lighting" } else { "audio" }), "{}", o.key);
    }
}

#[test]
fn defaults_are_power_on_values_or_what_the_device_had() {
    let m = wave_xlr();
    let mut dev = open(Model::WaveXlr, &m);
    let default = |dev: &WaveDevice, key: &str| dev.options().into_iter().find(|o| o.key == key).unwrap().default;
    assert_eq!(default(&dev, "ring_normal"), json!("#ffffff"));
    assert_eq!(default(&dev, "ring_muted"), json!("#ff0000"));
    assert_eq!(default(&dev, "ring_clipguard"), json!("#ff3700"));
    assert_eq!(default(&dev, "mix"), json!(0.0));
    assert_eq!(default(&dev, "dial"), json!("Gain"));
    assert_eq!(default(&dev, "clipguard"), json!(true));
    dev.set_option("gain", &json!(60)).unwrap();
    assert_eq!(value(&dev, "gain"), json!(60.0));
    assert_eq!(default(&dev, "gain"), json!(40.0), "what it had when Candela found it");
    let dev = open(Model::Neo, &neo());
    assert_eq!(default(&dev, "light_live"), json!(20.0));
}

#[test]
fn the_mix_runs_the_right_way_on_each_mk2() {
    for (model, bank, mic) in [(Model::XlrMk2, 2, 100.0), (Model::DockMk2, 1, 100.0), (Model::Wave3Mk2, 1, 0.0)] {
        let m = mk2(model, bank, FW_1015);
        let mut dev = open(model, &m);
        assert_eq!(value(&dev, "mix"), json!(mic), "{model:?}: byte 0 = 0");
        dev.set_option("mix", &json!(25)).unwrap();
        let b = m.memory(0x0001, wire::bank_index(bank))[0];
        assert_eq!(b, if model == Model::Wave3Mk2 { 50 } else { 150 }, "{model:?}");
    }
}

#[test]
fn the_wave3_mk2_low_cut_is_bit_1_and_bit_4_is_never_written() {
    let m = mk2(Model::Wave3Mk2, 1, Firmware(0, 2, 3));
    let mut dev = open(Model::Wave3Mk2, &m);
    dev.set_option("low_cut", &json!(true)).unwrap();
    assert_eq!(m.writes()[0].1[1], 0x08 | 0x02);
    assert!(!has(&dev, "low_impedance"));
    let low_cut = fields(Model::Wave3Mk2, None).into_iter().find(|f| f.key == "low_cut").unwrap();
    assert_eq!(low_cut.spans(), vec![(1, 0x02)]);
    assert_eq!(dev.wire.gate.forbidden(wire::block::SETTINGS, 1) & 0x10, 0x10);
}

#[test]
fn firmware_decides_the_equaliser_dynamics_gain_lock_and_clipguard() {
    let keys = |model: Model, fw: Option<Firmware>| -> Vec<String> {
        fields(model, fw).into_iter().map(|f| f.key).collect()
    };
    let k = keys(Model::XlrMk2, Some(FW_1014));
    assert!(k.contains(&"clipguard".into()) && !k.contains(&"gain_lock".into()) && !k.contains(&"eq".into()));
    assert!(!k.contains(&"expander".into()) && k.contains(&"voice_tune".into()));
    let k = keys(Model::XlrMk2, Some(FW_1015));
    assert!(k.contains(&"gain_lock".into()) && k.contains(&"eq4_q".into()) && k.contains(&"compressor".into()));
    let k = keys(Model::DockMk2, Some(FW_1015));
    assert!(k.contains(&"gain_lock".into()));
    let k = keys(Model::Wave3Mk2, Some(Firmware(0, 2, 2)));
    assert!(!k.contains(&"eq".into()) && k.contains(&"clipguard".into()) && !k.contains(&"gain_lock".into()));
    let k = keys(Model::Wave3Mk2, Some(Firmware(0, 2, 3)));
    assert!(k.contains(&"eq".into()));
    // The Pro: ClipGuard on 1.0.14 only, the equaliser from 1.0.14.
    let k = keys(Model::Pro, Some(FW_1014));
    assert!(k.contains(&"xlr1_clipguard".into()) && k.contains(&"xlr2_eq1_on".into()));
    let k = keys(Model::Pro, Some(FW_1015));
    assert!(!k.contains(&"xlr1_clipguard".into()) && k.contains(&"xlr2_eq1_on".into()));
    let k = keys(Model::Pro, None);
    assert!(!k.contains(&"xlr1_clipguard".into()) && !k.contains(&"xlr1_eq".into()));
    assert!(!k.iter().any(|k| k.contains("impedance")), "left out on the Pro until tested");
}

#[test]
fn ranges_and_steps_of_section_1() {
    let range = |model: Model, key: &str| -> (f64, f64, f64) {
        let f = fields(model, Some(FW_1015)).into_iter().find(|f| f.key == key).unwrap();
        match f.ui {
            super::fields::Ui::Number { min, max, step, .. } => (min, max, step),
            _ => panic!("{key}"),
        }
    };
    assert_eq!(range(Model::WaveXlr, "gain"), (0.0, 75.0, 0.5));
    assert_eq!(range(Model::XlrDock, "gain"), (0.0, 75.0, 0.5));
    assert_eq!(range(Model::Wave3, "gain"), (0.0, 40.0, 0.5));
    assert_eq!(range(Model::Neo, "gain"), (0.0, 30.0, 1.0));
    assert_eq!(range(Model::Neo, "headphones"), (-60.0, 0.0, 0.375));
    assert_eq!(range(Model::XlrMk2, "gain"), (0.0, 80.0, 1.0));
    assert_eq!(range(Model::Wave3Mk2, "gain"), (0.0, 40.0, 1.0));
    assert_eq!(range(Model::XlrMk2, "headphones"), (-60.0, 0.0, 0.25));
    assert_eq!(range(Model::XlrMk2, "eq1_gain"), (-12.0, 12.0, 0.25));
    assert_eq!(range(Model::XlrMk2, "eq1_freq"), (20.0, 20000.0, 1.0));
    assert_eq!(range(Model::XlrMk2, "eq1_q"), (0.1, 10.0, 0.01));
    // The expander's and compressor's own settings (section 4.7).
    assert_eq!(range(Model::XlrMk2, "expander_threshold"), (-60.0, -1.0, 1.0));
    assert_eq!(range(Model::XlrMk2, "expander_ratio"), (1.0, 3.0, 0.0625));
    assert_eq!(range(Model::XlrMk2, "expander_attack"), (1.0, 200.0, 1.0));
    assert_eq!(range(Model::XlrMk2, "expander_release"), (10.0, 1000.0, 1.0));
    assert_eq!(range(Model::XlrMk2, "expander_range"), (0.0, 60.0, 1.0));
    assert_eq!(range(Model::XlrMk2, "compressor_threshold"), (-60.0, -1.0, 1.0));
    assert_eq!(range(Model::XlrMk2, "compressor_ratio"), (1.0, 20.0, 1.0));
    assert_eq!(range(Model::XlrMk2, "compressor_attack"), (1.0, 300.0, 1.0));
    assert_eq!(range(Model::XlrMk2, "compressor_release"), (50.0, 1000.0, 1.0));
    assert_eq!(range(Model::XlrMk2, "compressor_make_up_gain"), (0.0, 20.0, 1.0));
    assert_eq!(range(Model::Pro, "line_in_gain"), (0.0, 20.0, 1.0));
    assert_eq!(range(Model::Pro, "usb_aux"), (-60.0, 0.0, 0.25));
    // Values out of range are clamped, and kept on the step.
    let m = neo();
    let mut dev = open(Model::Neo, &m);
    dev.set_option("headphones", &json!(-20.2)).unwrap();
    assert_eq!(value(&dev, "headphones"), json!(-20.25));
    dev.set_option("gain", &json!(99)).unwrap();
    assert_eq!(value(&dev, "gain"), json!(30.0));
    assert_eq!(&m.memory(0, 0x3300)[0..2], &[0x00, 0x1E]);
}

#[test]
fn light_levels_and_ring_colours_are_where_section_9_says() {
    let level = fields(Model::Neo, None).into_iter().find(|f| f.key == "light_live").unwrap();
    for (pct, byte) in [(0.0, 0x00u8), (17.0, 0x2B), (25.0, 0x40), (100.0, 0xFF)] {
        let mut b = P7;
        level.encode(&mut b, &json!(pct)).unwrap();
        assert_eq!(b[16], byte, "{pct}");
    }
    let spans = |model: Model, key: &str| fields(model, None).into_iter().find(|f| f.key == key).unwrap().spans();
    assert_eq!(spans(Model::WaveXlr, "ring_muted"), (15..18).map(|i| (i, 0xFF)).collect::<Vec<_>>());
    assert_eq!(spans(Model::WaveXlr, "ring_normal"), (18..27).map(|i| (i, 0xFF)).collect::<Vec<_>>());
    assert_eq!(spans(Model::WaveXlr, "ring_clipguard"), (29..32).map(|i| (i, 0xFF)).collect::<Vec<_>>());
    assert_eq!(spans(Model::Neo, "light_muted"), vec![(17, 0xFF)]);
    // No other model has a light option: the MK.2 ring and the Wave:3's are left out.
    let others = [Model::Wave1, Model::Wave3, Model::XlrDock, Model::Wave3Mk2, Model::XlrMk2, Model::DockMk2];
    for model in others.into_iter().chain([Model::Pro]) {
        assert!(fields(model, Some(FW_1015)).iter().all(|f| f.group != "lighting"), "{model:?}");
    }
}

#[test]
fn equaliser_bands_encode_and_decode() {
    let all = fields(Model::XlrMk2, Some(FW_1015));
    let get = |k: &str| all.iter().find(|f| f.key == k).unwrap().clone();
    let mut b = P9;
    get("eq2_type").encode(&mut b, &json!("Notch")).unwrap();
    assert_eq!(b[23], 0x06, "type 3 in bits 1–3, the on bit kept");
    get("eq2_gain").encode(&mut b, &json!(-4.25)).unwrap();
    assert_eq!(b[24] as i8, -17);
    get("eq2_q").encode(&mut b, &json!(2.0)).unwrap();
    assert_eq!(b[27] as i8, 19);
    get("eq2_freq").encode(&mut b, &json!(2500)).unwrap();
    assert_eq!(&b[25..27], &2500u16.to_le_bytes());
    // Bits 4–7 of a band's flag byte stay as they were.
    let mut b = P9;
    b[18] = 0x31;
    get("eq1_type").encode(&mut b, &json!("Low-pass")).unwrap();
    assert_eq!(b[18], (0x31 & !0x0E) | (5 << 1));
    // Types 6 and 7 are unknown: not shown.
    b[18] = 0x0E;
    assert_eq!(get("eq1_type").decode(&b), None);
    assert_eq!(BAND_TYPES.len(), 6);
}

// ── The expander's and compressor's own settings (section 4.7) ──────────────

/// Their keys, in the order they are offered: each half after its switch.
const DYNAMICS: [&str; 10] = [
    "expander_threshold",
    "expander_ratio",
    "expander_attack",
    "expander_release",
    "expander_range",
    "compressor_threshold",
    "compressor_ratio",
    "compressor_attack",
    "compressor_release",
    "compressor_make_up_gain",
];

/// The three MK.2 models on the first firmware that runs the dynamics on the unit.
fn mk2_with_dynamics() -> [(Model, u8, Firmware); 3] {
    [(Model::XlrMk2, 2, FW_1015), (Model::DockMk2, 2, FW_1015), (Model::Wave3Mk2, 1, Firmware(0, 2, 3))]
}

#[test]
fn dynamics_settings_at_their_limits_on_the_wire() {
    // Each setting at both ends of its range, from packet 9's block: only its own
    // bytes change, signed whole dB, sixteenths, 16-bit little-endian milliseconds.
    // The setting, the value, and the bytes from where it starts.
    let cases: [(&str, f64, usize, &[u8]); 20] = [
        ("expander_threshold", -60.0, 3, &[0xC4]),
        ("expander_threshold", -1.0, 3, &[0xFF]),
        ("expander_ratio", 1.0, 4, &[0x10]),
        ("expander_ratio", 3.0, 4, &[0x30]),
        ("expander_attack", 1.0, 5, &[0x01, 0x00]),
        ("expander_attack", 200.0, 5, &[0xC8, 0x00]),
        ("expander_release", 10.0, 7, &[0x0A, 0x00]),
        ("expander_release", 1000.0, 7, &[0xE8, 0x03]),
        ("expander_range", 0.0, 9, &[0x00]),
        ("expander_range", 60.0, 9, &[0x3C]),
        ("compressor_threshold", -60.0, 11, &[0xC4]),
        ("compressor_threshold", -1.0, 11, &[0xFF]),
        ("compressor_ratio", 1.0, 12, &[0x01]),
        ("compressor_ratio", 20.0, 12, &[0x14]),
        ("compressor_attack", 1.0, 13, &[0x01, 0x00]),
        ("compressor_attack", 300.0, 13, &[0x2C, 0x01]),
        ("compressor_release", 50.0, 15, &[0x32, 0x00]),
        ("compressor_release", 1000.0, 15, &[0xE8, 0x03]),
        ("compressor_make_up_gain", 0.0, 17, &[0x00]),
        ("compressor_make_up_gain", 20.0, 17, &[0x14]),
    ];
    for (model, bank, fw) in mk2_with_dynamics() {
        for (key, v, at, bytes) in cases {
            let m = mk2(model, bank, fw);
            let mut dev = open(model, &m);
            m.clear();
            dev.set_option(key, &json!(v)).unwrap();
            let w = m.writes();
            assert_eq!(w.len(), 1, "{model:?} {key} {v}");
            assert_eq!(w[0].0.bytes(), [0x41, 0x01, 0x04, 0x00, 0x03, bank, 0x26, 0x00]);
            let mut want = P9;
            want[at..at + bytes.len()].copy_from_slice(bytes);
            assert_eq!(w[0].1, want, "{model:?} {key} {v}");
            assert_eq!(value(&dev, key), json!(v), "{model:?} {key}: read back");
        }
    }
}

#[test]
fn dynamics_settings_clamp_and_snap_to_what_the_device_keeps() {
    let m = mk2(Model::XlrMk2, 2, FW_1015);
    let mut dev = open(Model::XlrMk2, &m);
    // Outside the range: the nearest end.
    let cases = [
        ("expander_threshold", json!(0), 3, 0xFF),
        ("expander_threshold", json!(-90), 3, 0xC4),
        ("expander_ratio", json!(0.5), 4, 0x10),
        ("expander_ratio", json!(8), 4, 0x30),
        ("expander_attack", json!(0), 5, 0x01),
        ("expander_range", json!(99), 9, 0x3C),
        ("compressor_ratio", json!(0), 12, 0x01),
        ("compressor_ratio", json!(40), 12, 0x14),
        ("compressor_make_up_gain", json!(-5), 17, 0x00),
        // Between steps: the nearest sixteenth, the nearest whole dB.
        ("expander_ratio", json!(2.46), 4, 0x27),
        ("expander_ratio", json!(1.0625), 4, 0x11),
        ("compressor_threshold", json!(-20.4), 11, 0xEC),
    ];
    for (key, v, at, byte) in cases {
        dev.set_option(key, &v).unwrap();
        assert_eq!(m.memory(0x0004, 0x0203)[at], byte, "{key} {v}");
    }
    // A sixteenth keeps all four decimals, both as set and as read.
    assert_eq!(value(&dev, "expander_ratio"), json!(1.0625));
    let ratio = fields(Model::XlrMk2, Some(FW_1015)).into_iter().find(|f| f.key == "expander_ratio").unwrap();
    assert_eq!(ratio.snap(json!(1.06)), json!(1.0625));
    assert_eq!(ratio.snap(json!(2.9)), json!(2.875));
}

#[test]
fn dynamics_settings_round_trip_and_touch_only_their_bytes() {
    let all = fields(Model::XlrMk2, Some(FW_1015));
    let mut seen = Vec::new();
    for key in DYNAMICS {
        let f = all.iter().find(|f| f.key == key).unwrap();
        let super::fields::Ui::Number { min, max, step, .. } = f.ui else { panic!("{key}") };
        let n = ((max - min) / step).round() as usize;
        for i in 0..=n {
            let v = min + i as f64 * step;
            let mut b = P9;
            f.encode(&mut b, &json!(v)).unwrap();
            assert_eq!(f.decode(&b), Some(json!(v)), "{key} {v}");
            let spans = f.spans();
            for (at, (new, old)) in b.iter().zip(&P9).enumerate() {
                let own = spans.iter().filter(|(i, _)| *i == at).fold(0, |m, (_, mask)| m | mask);
                assert_eq!((new ^ old) & !own, 0, "{key} {v}: byte {at}");
            }
        }
        seen.extend(f.spans().into_iter().map(|(at, _)| at));
    }
    // Together they cover bytes 3–9 and 11–17 exactly once each; 10 stays voice
    // tune's.
    seen.sort_unstable();
    assert_eq!(seen, (3..=9).chain(11..=17).collect::<Vec<_>>());
}

#[test]
fn dynamics_settings_only_on_the_mk2_family_where_the_dynamics_run_on_the_unit() {
    let keys = |model: Model, fw: Option<Firmware>| -> Vec<String> {
        fields(model, fw).into_iter().map(|f| f.key).collect()
    };
    let offered = |model: Model, fw: Option<Firmware>| {
        let k = keys(model, fw);
        let n = DYNAMICS.iter().filter(|d| k.contains(&d.to_string())).count();
        assert!(n == 0 || n == DYNAMICS.len(), "{model:?} {fw:?}: all or none");
        n > 0
    };
    for (model, _, fw) in mk2_with_dynamics() {
        assert!(offered(model, Some(fw)), "{model:?}");
    }
    assert!(offered(Model::XlrMk2, Some(Firmware(1, 1, 0))), "later firmware too");
    let without = [
        (Model::XlrMk2, Some(FW_1014)),
        (Model::XlrMk2, None),
        (Model::DockMk2, Some(Firmware(1, 0, 0))),
        (Model::DockMk2, None),
        (Model::Wave3Mk2, Some(Firmware(0, 2, 2))),
        (Model::Wave3Mk2, None),
    ];
    for (model, fw) in without {
        assert!(!offered(model, fw), "{model:?} {fw:?}");
    }
    // Never on the Pro, whatever its firmware, nor on the first generation.
    let words = ["threshold", "ratio", "attack", "release", "range", "makeup"];
    for fw in ALL_FW.into_iter().chain([Some(Firmware(1, 1, 0))]) {
        for model in [Model::Pro, Model::Wave1, Model::Wave3, Model::Neo, Model::WaveXlr, Model::XlrDock] {
            let k = keys(model, fw);
            assert!(!k.iter().any(|k| words.iter().any(|w| k.contains(w))), "{model:?} {fw:?}");
        }
    }
    let mut dev = open(Model::Pro, &pro(FW_1014));
    assert!(dev.set_option("xlr1_expander_threshold", &json!(-30)).is_err());
    assert!(dev.set_option("expander_threshold", &json!(-30)).is_err());

    // On a device: each half follows its switch, on_device, in "audio", with the
    // units of section 4.7.
    let dev = open(Model::XlrMk2, &mk2(Model::XlrMk2, 2, FW_1015));
    let options = dev.options();
    let order: Vec<&str> = options.iter().map(|o| o.key.as_str()).collect();
    let at = |key: &str| order.iter().position(|k| *k == key).unwrap();
    assert_eq!(&order[at("expander") + 1..=at("expander") + 5], &DYNAMICS[..5]);
    assert_eq!(&order[at("compressor") + 1..=at("compressor") + 5], &DYNAMICS[5..]);
    let units = ["dB", ":1", "ms", "ms", "dB", "dB", ":1", "ms", "ms", "dB"];
    for (key, unit) in DYNAMICS.iter().zip(units) {
        let o = options.iter().find(|o| o.key == *key).unwrap();
        assert!(o.on_device && o.group.as_deref() == Some("audio"), "{key}");
        assert!(matches!(&o.kind, OptionKind::Number { unit: u, .. } if u == unit), "{key}");
        assert!(!o.help.is_empty() && !o.label.is_empty(), "{key}");
    }
    let dev = open(Model::XlrMk2, &mk2(Model::XlrMk2, 2, FW_1014));
    assert!(DYNAMICS.iter().all(|k| !has(&dev, k)) && has(&dev, "voice_tune_strength"));
}

#[test]
fn the_gate_opens_bytes_3_to_17_only_for_these_settings() {
    let bytes: Vec<usize> = (3..=9).chain(11..=17).collect();
    // Open, whole bytes, on the MK.2 family where the dynamics run on the unit.
    for (model, _, fw) in mk2_with_dynamics() {
        for &at in &bytes {
            let mut g = gate(model, Some(fw));
            let r = flip(&mut g, wire::block::SETTINGS, at, 0xFF);
            assert!(!r.is_empty() && r.iter().all(Result::is_ok), "{model:?} byte {at}: {r:?}");
        }
    }
    // Closed below that firmware and without it.
    let closed = [
        (Model::XlrMk2, Some(FW_1014)),
        (Model::XlrMk2, None),
        (Model::DockMk2, Some(Firmware(1, 0, 0))),
        (Model::DockMk2, None),
        (Model::Wave3Mk2, Some(Firmware(0, 2, 2))),
        (Model::Wave3Mk2, None),
    ];
    for (model, fw) in closed {
        for &at in &bytes {
            let mut g = gate(model, fw);
            let r = flip(&mut g, wire::block::SETTINGS, at, 0x01);
            assert!(!r.is_empty() && r.iter().all(Result::is_err), "{model:?} {fw:?} byte {at}");
        }
    }
    // Closed on both of the Pro's inputs, whatever its firmware.
    for fw in ALL_FW {
        for at in bytes.iter().flat_map(|&at| [at, at + 38]) {
            let mut g = gate(Model::Pro, fw);
            let r = flip(&mut g, wire::block::SETTINGS, at, 0x01);
            assert!(!r.is_empty() && r.iter().all(Result::is_err), "Pro {fw:?} byte {at}");
        }
    }
    // A write may change only the bytes of the setting being set: the threshold's
    // write can't carry the ratio, nor the attack's the release.
    let all = fields(Model::XlrMk2, Some(FW_1015));
    let mut g = gate(Model::XlrMk2, Some(FW_1015));
    let w = wire::vendor_write(2, wire::block::SETTINGS, 38);
    g.note_read(&wire::vendor_read(2, wire::block::SETTINGS, 38), &P9);
    for key in DYNAMICS {
        let spans = all.iter().find(|f| f.key == key).unwrap().spans();
        let mut own = P9;
        for &(at, _) in &spans {
            own[at] ^= 0xFF;
        }
        assert!(g.check_write(&w, &own, &spans).is_ok(), "{key}");
        for other in (3..=17).filter(|at| !spans.iter().any(|(i, _)| i == at)) {
            let mut data = own;
            data[other] ^= 0x01;
            let e = g.check_write(&w, &data, &spans).unwrap_err();
            assert!(e.contains(&format!("byte {other} changes outside the setting being set")), "{key}: {e}");
        }
    }
}

#[test]
fn xlr_mk2_meters_and_status_as_sensors() {
    let m = mk2(Model::XlrMk2, 2, FW_1015);
    let mut dev = open(Model::XlrMk2, &m);
    let r = dev.sensor_readings();
    let get = |label: &str| r.iter().find(|s| s.label == label).unwrap();
    assert_eq!(get("Input level").value, -10.0, "the louder of 0x30 and 0x28");
    assert_eq!(get("Input level").unit, "dBFS");
    assert_eq!(get("Expander gain reduction").value, 3.0);
    assert_eq!(get("Compressor gain reduction").value, 6.0);
    assert_eq!(get("Microphone plugged in").value, 1.0);
    assert_eq!(get("Headphones plugged in").value, 0.0);
    assert!(r.iter().all(|s| s.id.starts_with(&dev.info().id)));
    // The floor.
    let mut meters = vec![0u8; 21];
    meters[0] = 0xFF;
    meters[1] = 0xF8;
    m.state().memory.insert((0x0002, 0x0203), meters);
    let r = dev.sensor_readings();
    assert_eq!(r.iter().find(|s| s.label == "Input level").unwrap().value, -60.0);
    // At most ten times a second.
    let timing = Timing { min_meters: Duration::from_millis(100), ..FAST };
    let mut dev = open_with(Model::XlrMk2, &m, timing);
    m.clear();
    dev.sensor_readings();
    dev.sensor_readings();
    assert_eq!(m.reads().len(), 2, "one meters and one status read");
    // Not on older firmware, and not on the other models.
    let mut dev = open(Model::XlrMk2, &mk2(Model::XlrMk2, 2, FW_1014));
    assert!(dev.sensor_readings().is_empty());
    let mut dev = open(Model::DockMk2, &mk2(Model::DockMk2, 1, FW_1015));
    assert!(dev.sensor_readings().is_empty());
}

#[test]
fn refresh_shows_what_the_dial_changed() {
    let m = wave_xlr();
    let mut dev = open(Model::WaveXlr, &m);
    let mut block = P1;
    block[0..2].copy_from_slice(&[0x00, 0x32]);
    m.state().memory.insert((0x0000, 0x3303), block.to_vec());
    dev.refresh().unwrap();
    assert_eq!(value(&dev, "gain"), json!(50.0));
    assert!(m.writes().is_empty());
    // Not more often than allowed.
    let timing = Timing { min_refresh: Duration::from_secs(5), ..FAST };
    let mut dev = open_with(Model::WaveXlr, &m, timing);
    m.clear();
    dev.refresh().unwrap();
    assert!(m.reads().is_empty());
}

#[test]
fn the_device_list_and_ids() {
    assert_eq!(SUPPORTED.len(), 9);
    for (s, m) in SUPPORTED.iter().zip(Model::ALL) {
        assert_eq!((s.vid, s.pid), (VID, Some(m.pid())));
        assert!(s.experimental && s.driver == DRIVER && s.vendor == "Elgato");
        assert_eq!(opened(VID, m.pid()), Some(m));
    }
    assert_eq!(device_id(Model::XlrMk2, Some(" ABC 123 "), "1-4"), "elgato_wave:0fd9:00b6:ABC_123");
    assert_eq!(device_id(Model::Neo, None, "3-1.2"), "elgato_wave:0fd9:0098:usb-3-1.2");
    let info = device_info(Model::Pro, Some(""), "2-1");
    assert_eq!((info.serial, info.location.as_str()), (None, "usb 2-1"));
    assert_eq!(neo_version(0x0350), "3.50");
}

#[test]
fn no_lighting_frames_and_no_battery() {
    let m = wave_xlr();
    let mut dev = open(Model::WaveXlr, &m);
    assert!(dev.zones().is_empty());
    assert_eq!(dev.capabilities().output, candela_core::OutputMode::EffectsOnly);
    assert!(dev.battery().is_none());
    m.clear();
    dev.write_frame(&[]).unwrap();
    dev.keepalive().unwrap();
    assert!(m.log().is_empty(), "the timer sends nothing on its own");
}

#[test]
fn every_setup_is_eight_bytes_little_endian() {
    let s = wire::vendor_read(2, 0x0004, 38);
    assert_eq!(s.bytes(), [0xC1, 0x01, 0x04, 0x00, 0x03, 0x02, 0x26, 0x00]);
    assert_eq!(s.to_string(), "C1 01 04 00 03 02 26 00");
    assert!(s.reads() && !wire::vendor_write(2, 4, 38).reads());
}

//! `candela probe astral`: reads ASUS Power Detector+ on ROG Astral cards once,
//! and prints every register GPU Tweak III reads, raw and decoded, with each
//! NVIDIA fan's speed from NVML, to compare with GPU Tweak III on the same PC.
//!
//! Unlike `candela probe`, this one talks to the chip, but only reads: one I²C
//! read per register at 0x2B, the chip's address, on the I²C port of a card
//! recognised by its PCI subsystem id ([`asus_power::CARDS`]). Nothing is written
//! to the chip, no other card's port is opened and no address is scanned. Each
//! read is one transaction in NVIDIA's driver, so it can run next to a Candela
//! service or GPU Tweak III using the same port. NVML is only read.

use candela_gpu::Vendor;
use candela_smbus::asus_power::{
    self, Card, IdRegisters, PinLevel, identify, input_volts, parse_board_temps, parse_pins,
    parse_total, thermal_map, totals,
};
use std::fmt::Write as _;

pub const USAGE: &str = "\
candela probe astral: ASUS Power Detector+ and the thermal map of ROG Astral
cards, read once, to compare with GPU Tweak III.

Usage: candela probe astral

Reads the registers GPU Tweak III reads from the card's Power Detector+ chip
(an ITE IT8915 at I2C address 0x2B), prints them raw and decoded, and adds each
NVIDIA fan's speed from NVML. Keep GPU Tweak III open next to it and compare
the numbers listed at the end. Only ASUS ROG Astral cards Candela recognises by
their PCI ids are read.

Reads only: nothing is written to the chip or the card. On Linux, reading the
card's I2C port needs root (sudo candela probe astral) or access to /dev/i2c-*.

Options:
  -h, --help         Show this help
";

/// The registers read, in order, with what each holds.
const REGISTERS: &[(u8, usize, &str)] = &[
    (0x1E, 1, "firmware version, low byte"),
    (0x1F, 1, "firmware version, high byte"),
    (0x20, 1, "chip id (0x15 on firmware before 0x510)"),
    (0x21, 1, "chip id (0x89 on firmware before 0x510)"),
    (0xFC, 1, "read together with 0xFD"),
    (
        0xFD,
        1,
        "features from firmware 0x510: bit 1 pins, bit 2 thermal map",
    ),
    (0x80, 24, "the six pins, pin 6 first: (mV, mA) big-endian"),
    (0x98, 4, "GPU Tweak III's total power channel: (mV, mA)"),
    (0x60, 16, "the thermal map's eight words, 0.1 °C"),
    (0xA0, 4, "an eighth (mV, mA) channel, meaning unknown"),
    (
        0xC0,
        12,
        "three counters (GPU Tweak III's mileage), u32 big-endian",
    ),
];

/// What one card's chip answered.
pub struct Dump {
    pub card: &'static Card,
    pub location: String,
    pub reads: Vec<(u8, Result<Vec<u8>, String>)>,
}

/// One NVIDIA card's fans, as NVML reports them.
pub struct Fans {
    pub name: String,
    /// Its PCI address and ids, such as "01:00.0, 10DE:2B85, subsystem
    /// 1043:89E3".
    pub pci: Option<String>,
    /// (percent, rpm) per fan, in NVML's order.
    pub fans: Vec<(Option<f64>, Option<f64>)>,
}

/// `candela probe astral ARGS`: prints the report and returns the exit code.
pub fn command(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        None => {}
        Some("-h" | "--help") => {
            print!("{USAGE}");
            return 0;
        }
        Some(other) => {
            eprintln!("error: unknown option {other}\n\n{USAGE}");
            return 2;
        }
    }
    let found = asus_power::open_all();
    let dumps: Vec<Dump> = found
        .detectors
        .iter()
        .map(|d| Dump {
            card: d.card,
            location: d.location.clone(),
            reads: REGISTERS
                .iter()
                .map(|&(reg, len, _)| (reg, d.read_raw(reg, len).map_err(|e| e.to_string())))
                .collect(),
        })
        .collect();
    print!("{}", report(&dumps, &found.notes, &nvml_fans()));
    0
}

/// Every NVIDIA card's fans, read through NVML (reads only).
fn nvml_fans() -> Vec<Fans> {
    let mut opened = candela_gpu::open(false);
    let mut out = Vec::new();
    for backend in &mut opened.backends {
        for g in backend.read() {
            if g.vendor != Vendor::Nvidia {
                continue;
            }
            out.push(Fans {
                name: g.name.clone(),
                pci: g.pci.map(|p| {
                    format!(
                        "{:02x}:{:02x}.{}, {:04X}:{:04X}, subsystem {:04X}:{:04X}",
                        p.bus,
                        p.device,
                        p.function,
                        p.vendor,
                        p.device_id,
                        p.subsystem_vendor,
                        p.subsystem_device
                    )
                }),
                fans: g.live.fans.iter().map(|f| (f.percent, f.rpm)).collect(),
            });
        }
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn be16(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

fn temp(t: Option<f64>) -> String {
    t.map_or_else(|| "–".into(), |c| format!("{c:.1}"))
}

/// The report: each card's registers, raw and decoded, the fans, and what to
/// compare with GPU Tweak III.
pub fn report(dumps: &[Dump], notes: &[String], fans: &[Fans]) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "candela probe astral: ASUS Power Detector+, read once (reads only, writes nothing)\n"
    );
    if dumps.is_empty() {
        let _ = writeln!(
            s,
            "No ROG Astral card with Power Detector+ was found (Candela recognises {} ASUS ids; each NVIDIA card's ids are below).",
            asus_power::CARDS.len()
        );
    }
    for note in notes {
        let _ = writeln!(s, "Note: {note}");
    }
    for d in dumps {
        card_report(&mut s, d);
    }
    let _ = writeln!(s, "\nNVIDIA fans (NVML):");
    if fans.is_empty() {
        let _ = writeln!(s, "  none: NVML found no NVIDIA card");
    }
    for f in fans {
        let each: Vec<String> = f
            .fans
            .iter()
            .enumerate()
            .map(|(i, (pct, rpm))| {
                let pct = pct.map_or_else(|| "–".into(), |p| format!("{p:.0} %"));
                let rpm = rpm.map_or_else(|| "– rpm".into(), |r| format!("{r:.0} rpm"));
                format!("fan {} {pct} {rpm}", i + 1)
            })
            .collect();
        let fastest = f
            .fans
            .iter()
            .filter_map(|(_, r)| *r)
            .fold(None, |m: Option<f64>, r| Some(m.map_or(r, |m| m.max(r))));
        let _ = writeln!(
            s,
            "  {}{}: {}{}",
            f.name,
            f.pci
                .as_ref()
                .map_or_else(String::new, |a| format!(" (PCI {a})")),
            if each.is_empty() {
                "no fans reported".into()
            } else {
                each.join(", ")
            },
            fastest.map_or_else(String::new, |r| format!("; fastest {r:.0} rpm")),
        );
    }
    let _ = writeln!(
        s,
        "\nCompare with GPU Tweak III, under a steady load (a game or benchmark), a few times:\n\
         - Power Detector+, Pin 1 to Pin 6: the pin currents above, same numbering.\n\
         - Its total power: the 0x98 line; its input voltage: pin 6's voltage.\n\
         - The thermal map, Top, Left, Right and Bottom: the map line; its centre is the GPU temperature.\n\
         - The rpm next to the thermal map: the fastest fan above.\n\
         - The fan speeds \"Sides\" and \"Center & Rear\": which NVML fan follows which."
    );
    s
}

fn card_report(s: &mut String, d: &Dump) {
    let _ = writeln!(
        s,
        "{} (subsystem {:04X}:{:04X}{})",
        d.card.name,
        asus_power::ASUS,
        d.card.subsystem,
        if d.card.confirmed {
            ""
        } else {
            ", not yet reported by an owner"
        }
    );
    let _ = writeln!(
        s,
        "  Port: {}, address 0x{:02X}",
        d.location,
        asus_power::ADDRESS
    );
    let get = |reg: u8| {
        d.reads
            .iter()
            .find(|(r, _)| *r == reg)
            .and_then(|(_, b)| b.as_ref().ok())
    };
    for &(reg, len, what) in REGISTERS {
        let raw = match d.reads.iter().find(|(r, _)| *r == reg) {
            Some((_, Ok(b))) => hex(b),
            Some((_, Err(e))) => format!("error: {e}"),
            None => "not read".into(),
        };
        let _ = writeln!(
            s,
            "  0x{reg:02X} ({len} byte{}): {raw}   [{what}]",
            if len == 1 { "" } else { "s" }
        );
    }
    // The identification, as GPU Tweak III decides it.
    let byte = |reg| get(reg).and_then(|b| b.first().copied());
    match (byte(0x1E), byte(0x1F)) {
        (Some(lo), Some(hi)) => {
            let version = u16::from_le_bytes([lo, hi]);
            let regs = IdRegisters {
                version,
                chip_id: byte(0x20).zip(byte(0x21)).map(|(a, b)| [a, b]),
                features: byte(0xFD),
            };
            // Each firmware is judged by the registers GPU Tweak III reads for it.
            let regs = if version >= 0x510 {
                IdRegisters {
                    chip_id: None,
                    ..regs
                }
            } else {
                IdRegisters {
                    features: None,
                    ..regs
                }
            };
            let _ = match identify(&regs) {
                Ok(chip) => writeln!(
                    s,
                    "  Identifies: firmware {:#06x}, features {:#x} (pins: {}, thermal map: {})",
                    chip.version,
                    chip.features,
                    if chip.pins() { "yes" } else { "no" },
                    if chip.thermal_map() { "yes" } else { "no" }
                ),
                Err(e) => writeln!(s, "  Doesn't identify as Power Detector+: {e}"),
            };
        }
        _ => {
            let _ = writeln!(s, "  The firmware version couldn't be read.");
        }
    }
    if let Some(b) = get(0x80) {
        match parse_pins(b) {
            Ok(pins) => {
                for (i, p) in pins.iter().enumerate() {
                    let _ = writeln!(
                        s,
                        "  Pin {}: {:.2} V  {:.2} A  {:.1} W  {}",
                        i + 1,
                        p.volts,
                        p.amps,
                        p.watts(),
                        PinLevel::of(p.amps).as_str()
                    );
                }
                let t = totals(&pins);
                let _ = writeln!(
                    s,
                    "  Pins together: {:.1} W, {:.2} A; busiest pin {} at {:.2} A. Input voltage (pin 6): {:.2} V",
                    t.watts,
                    t.amps,
                    t.max_pin,
                    t.max_amps,
                    input_volts(&pins)
                );
            }
            Err(e) => {
                let _ = writeln!(s, "  Pins: {e}");
            }
        }
    }
    if let Some(b) = get(0x98) {
        let _ = match parse_total(b) {
            Ok(w) => writeln!(
                s,
                "  Total power (GPU Tweak III's, twice 0x98): {:.2} V x {:.2} A x 2 = {w:.1} W",
                f64::from(be16(b, 0)) / 1000.0,
                f64::from(be16(b, 2)) / 1000.0
            ),
            Err(e) => writeln!(s, "  Total power: {e}"),
        };
    }
    if let Some(b) = get(0x60) {
        match parse_board_temps(b) {
            Ok(w) => {
                let words: Vec<String> = w.iter().map(|t| temp(*t)).collect();
                let m = thermal_map(&w);
                let _ = writeln!(s, "  Words w0 to w7: {} °C", words.join(" "));
                if let Ok(raw) = asus_power::parse_board_words(b) {
                    let _ = writeln!(s, "  Raw: {}", asus_power::words_text(&raw));
                }
                let named: Vec<String> =
                    asus_power::BOARD_WORDS.iter().zip(&w).enumerate().map(|(i, (n, t))| format!("w{i} {} {}", n.name, temp(*t))).collect();
                let confirmed = if asus_power::BOARD_NAMES_CONFIRMED { "confirmed" } else { "by GPU Tweak III's side; which sensor on the board each is isn't known" };
                let _ = writeln!(s, "  Names ({confirmed}): {}", named.join(", "));
                if let Some(board) = asus_power::board_layout(d.card.subsystem) {
                    let shown: Vec<String> = board
                        .spots
                        .iter()
                        .map(|c| format!("{} w{} {}", c.name, c.word, w.get(c.word).map_or("-".into(), |t| temp(*t))))
                        .collect();
                    let _ = writeln!(s, "  On the website's map (the order within a side is a guess; your own placing isn't in it): {}", shown.join(", "));
                }
                let _ = writeln!(
                    s,
                    "  Thermal map: top {}, left {}, right {}, bottom {} °C (centre: the GPU temperature)",
                    temp(m.top),
                    temp(m.left),
                    temp(m.right),
                    temp(m.bottom)
                );
            }
            Err(e) => {
                let _ = writeln!(s, "  Thermal map: {e}");
            }
        }
    }
    if let Some(b) = get(0xA0).filter(|b| b.len() >= 4) {
        let _ = writeln!(
            s,
            "  Eighth channel: {:.2} V, {:.2} A",
            f64::from(be16(b, 0)) / 1000.0,
            f64::from(be16(b, 2)) / 1000.0
        );
    }
    if let Some(b) = get(0xC0).filter(|b| b.len() >= 12) {
        let counters: Vec<String> = b
            .chunks(4)
            .take(3)
            .map(|c| u32::from_be_bytes([c[0], c[1], c[2], c[3]]).to_string())
            .collect();
        let _ = writeln!(s, "  Counters: {}", counters.join(", "));
    }
    let _ = writeln!(s);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a chip with firmware 0x0512 answers, at idle.
    fn astral() -> Dump {
        let pins: Vec<u8> = [
            (11_920u16, 400u16),
            (11_900, 380),
            (11_910, 0),
            (11_900, 410),
            (11_910, 390),
            (11_900, 420),
        ]
        .iter()
        .rev()
        .flat_map(|(v, a)| v.to_be_bytes().into_iter().chain(a.to_be_bytes()))
        .collect();
        let temps: Vec<u8> = [453u16, 476, 473, 467, 488, 481, 423, 453]
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect();
        let reads = vec![
            (0x1E, Ok(vec![0x12])),
            (0x1F, Ok(vec![0x05])),
            (0x20, Ok(vec![0x00])),
            (0x21, Ok(vec![0x00])),
            (0xFC, Ok(vec![0x00])),
            (0xFD, Ok(vec![0x06])),
            (0x80, Ok(pins)),
            (
                0x98,
                Ok([11_900u16.to_be_bytes(), 1_000u16.to_be_bytes()].concat()),
            ),
            (0x60, Ok(temps)),
            (0xA0, Err("the chip didn't answer".to_string())),
            (0xC0, Ok(vec![0, 0, 1, 0, 0, 0, 0, 2, 0, 0, 0, 3])),
        ];
        Dump {
            card: &asus_power::CARDS[0],
            location: "NVAPI GPU 0 (PCI 01:00.0), I2C port 1".into(),
            reads,
        }
    }

    #[test]
    fn prints_each_register_raw_and_decoded() {
        let fans = [Fans {
            name: "NVIDIA GeForce RTX 5090".into(),
            pci: Some("01:00.0, 10DE:2B85, subsystem 1043:89E3".into()),
            fans: vec![(Some(30.0), Some(497.0)), (Some(30.0), Some(573.0))],
        }];
        let r = report(&[astral()], &[], &fans);
        assert!(
            r.contains("ROG Astral RTX 5090 OC (subsystem 1043:89E3)"),
            "{r}"
        );
        assert!(r.contains("0x1E (1 byte): 12"));
        // Firmware from 0x510 is judged by its features; its chip id isn't asked.
        assert!(
            r.contains("Identifies: firmware 0x0512, features 0x6 (pins: yes, thermal map: yes)"),
            "{r}"
        );
        // Pin 1 is the last pair on the wire; pin 3 carries nothing: ASUS warns.
        assert!(r.contains("Pin 1: 11.92 V  0.40 A"), "{r}");
        assert!(r.contains("Pin 3: 11.91 V  0.00 A  0.0 W  warning"), "{r}");
        assert!(r.contains("Input voltage (pin 6): 11.90 V"), "{r}");
        assert!(r.contains("11.90 V x 1.00 A x 2 = 23.8 W"), "{r}");
        assert!(r.contains("left 45.3, right 47.7, bottom 48.8 °C"), "{r}");
        // One word per chip of the board.
        assert!(r.contains("SU317 w7 45.3, SU310 w0 45.3, SU316 w3 46.7, SU315 w1 47.6"), "{r}");
        assert!(r.contains("SU314 w5 48.1, SU313 w2 47.3, SU311 w6 42.3, SU312 w4 48.8"), "{r}");
        assert!(
            r.contains("0xA0 (4 bytes): error: the chip didn't answer"),
            "{r}"
        );
        assert!(r.contains("Counters: 256, 2, 3"), "{r}");
        assert!(
            r.contains("fan 1 30 % 497 rpm, fan 2 30 % 573 rpm; fastest 573 rpm"),
            "{r}"
        );
        // The ids show which card it is, also when Candela doesn't list it.
        assert!(
            r.contains("RTX 5090 (PCI 01:00.0, 10DE:2B85, subsystem 1043:89E3): fan 1"),
            "{r}"
        );
        assert!(r.contains("Pin 1 to Pin 6"));
    }

    #[test]
    fn says_so_when_there_is_nothing_to_read() {
        let r = report(
            &[],
            &["ROG Astral RTX 5090 OC: no permission to open /dev/i2c-4".into()],
            &[],
        );
        assert!(r.contains("No ROG Astral card with Power Detector+ was found"));
        assert!(r.contains("Note: ROG Astral RTX 5090 OC: no permission"));
        assert!(r.contains("none: NVML found no NVIDIA card"));
    }

    #[test]
    fn a_chip_that_does_not_identify_is_named() {
        let mut d = astral();
        d.reads[1] = (0x1F, Ok(vec![0x04]));
        let r = report(&[d], &[], &[]);
        assert!(
            r.contains("Doesn't identify as Power Detector+: it isn't an IT8915"),
            "{r}"
        );
    }
}

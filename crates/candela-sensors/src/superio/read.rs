//! One reading round of one chip (7.2), inside one mutex hold: fan speeds, what
//! each output does, temperatures labelled by their source and voltages at the
//! pin. Nothing here writes anything but index, bank and page selections.

use super::chips::{Layout, MainBits, Temps};
use super::detect::Found;
use super::headers;
use super::lpc::{Io, LpcError, LpcResult};
use super::regs::{self, ec, ite, nct};
use std::collections::BTreeSet;

/// One fan input.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FanRead {
    pub n: u8,
    /// `None`: no valid reading this round.
    pub rpm: Option<u32>,
}

/// One output (header).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OutRead {
    pub n: u8,
    /// The duty it runs at now, 0 to 255, when the chip shows it.
    pub now: Option<u8>,
    /// Nuvoton: the mode byte; ITE: the control byte.
    pub mode: Option<u8>,
    /// It runs in manual mode.
    pub manual: Option<bool>,
    /// EC layout: the command register of a channel Candela may drive (7.3.3.1;
    /// open question 48 watches it instead of the duty now).
    pub command: Option<u8>,
}

/// A temperature or voltage.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Value {
    /// The id's last part, such as `systin` or `in7`.
    pub key: String,
    pub label: String,
    pub value: f64,
}

/// What one round read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Round {
    pub fans: Vec<FanRead>,
    pub outputs: Vec<OutRead>,
    pub temps: Vec<Value>,
    pub volts: Vec<Value>,
    /// Nuvoton: battery monitoring on (0x5D bit 0).
    pub battery_live: Option<bool>,
    /// Nuvoton: header 1 is a DC output (0x004 bit 0).
    pub header1_dc: Option<bool>,
    /// EC layout, on the boards Candela drives: the fan engine's status (0xCF8).
    pub ec_status: Option<u8>,
}

/// Which fans and outputs (1-based) a chip has, as far as it tells.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Presence {
    pub fans: Vec<u8>,
    pub outputs: Vec<u8>,
    /// Outputs shown only once they show a speed or a duty change (10.2).
    pub maybe: Vec<u8>,
    /// Outputs that are read but not driven: their bit of 0x13 reads clear on a
    /// chip whose 0x13 Candela never writes (open question 40).
    pub refused: Vec<u8>,
    /// EC layout: the outputs whose command is read each round, those of the map
    /// the board's identity gave (open question 47); set after the identity check.
    pub commands: Vec<u8>,
}

/// The source code names of 4.1.6: id part and label.
pub(crate) fn source_name(code: u8) -> (String, String) {
    let fixed = |k: &str, l: &str| (k.to_string(), l.to_string());
    match code {
        1 => fixed("systin", "SYSTIN"),
        2 => fixed("cputin", "CPUTIN"),
        3..=7 => (format!("auxtin{}", code - 3), format!("AUXTIN{}", code - 3)),
        8 | 9 => (
            format!("smbus{}", code - 8),
            format!("SMBus master {}", code - 8),
        ),
        10 => fixed("tsensor", "TSENSOR"),
        16 | 17 => (
            format!("peci{}", code - 16),
            format!("PECI agent {}", code - 16),
        ),
        18 => fixed("pch_cpu_max", "Chipset, highest CPU value"),
        19 => fixed("pch_die", "Chipset die"),
        20 => fixed("pch_cpu", "Chipset's CPU value"),
        21 => fixed("pch_memory", "Chipset memory controller"),
        22..=25 => {
            let i = code - 22;
            (
                format!("dimm{i}"),
                format!("DIMM {} of agent {}", i % 2, i / 2),
            )
        }
        26 | 27 => (
            format!("byte{}", code - 26),
            format!("Byte temperature {}", code - 26),
        ),
        28 | 29 => (
            format!("peci{}_calibrated", code - 28),
            format!("Calibrated PECI {}", code - 28),
        ),
        31 => fixed("virtual", "Virtual"),
        // Codes 4.1.6 doesn't name, 0 among them (open question 25).
        n => (format!("source{n}"), format!("Source {n}")),
    }
}

/// The fans and outputs a chip has (10.2, 4.2, 4.4). ITE and EC chips are asked;
/// `ask` runs only for them.
pub(crate) fn presence(
    io: &mut Io<'_>,
    found: &Found,
    board: &super::BoardName,
) -> LpcResult<Presence> {
    let chip = &found.chip;
    let all = |n: u8| (1..=n).collect::<Vec<u8>>();
    match chip.layout {
        Layout::Classic => {
            if let Some(pins) = found.pins {
                let (fans, outs) = pins.present(chip.pins);
                let pick =
                    |v: [bool; 7], n: u8| (1..=n).filter(|i| v[usize::from(*i) - 1]).collect();
                Ok(Presence {
                    fans: pick(fans, chip.fans),
                    outputs: pick(outs, chip.outputs),
                    ..Presence::default()
                })
            } else {
                // No rules for this chip: 1 to 5, and 6 and 7 where 2.1 says so; all
                // but 1 and 2 hidden until they show something (10.2).
                Ok(Presence {
                    fans: all(chip.fans),
                    outputs: all(chip.outputs),
                    maybe: (3..=chip.outputs).collect(),
                    ..Presence::default()
                })
            }
        }
        Layout::Ite => {
            let Some(parts) = chip.ite else {
                return Err(LpcError::Wrong("ITE chip without its details".into()));
            };
            let base = found.base;
            regs::ite_bank0(io, base, &parts)?;
            let main = regs::ite_read(io, base, 0x13, &parts)?;
            let counting = regs::ite_read(io, base, ite::COUNTING, &parts)?;
            let divisors = regs::ite_read(io, base, ite::DIVISORS, &parts)?;
            let fan_on = |n: u8| match n {
                1..=3 => main >> (3 + n) & 1 != 0,
                4 => counting & 0x10 != 0,
                5 => counting & 0x20 != 0,
                6 if parts.fan6_in_0b => divisors & 0x08 != 0,
                6 => counting & 0x04 != 0,
                _ => false,
            };
            // 10.2's rule, on every ITE chip with six outputs (open question 34).
            let six = chip.outputs == 6;
            // The IT8613E: outputs 2 and 3 only, fans 2 and 3 and those outputs
            // as its pins say (open question 39).
            let (r27, r29) = found.ite_pins.unwrap_or((0, 0));
            let pinned_out = |n: u8| match n {
                2 => r29 & 0x02 == 0,
                3 => r27 & 0x40 == 0,
                _ => true,
            };
            let pinned_fan = |n: u8| match n {
                2 => r29 & 0x04 == 0,
                3 => r27 & 0x80 == 0,
                _ => true,
            };
            let out_on = |n: u8| {
                let wired = match n {
                    5 if six => divisors & 0xC0 != 0xC0,
                    6 if six => divisors & 0x08 != 0,
                    _ => true,
                };
                wired
                    && parts.drive_mask >> (n - 1) & 1 != 0
                    && (!parts.gpio_pins || pinned_out(n))
            };
            let outputs: Vec<u8> = (1..=chip.outputs).filter(|n| out_on(*n)).collect();
            let refused = outputs
                .iter()
                .copied()
                .filter(|&n| parts.main == MainBits::Never && n <= 3 && main >> (n - 1) & 1 == 0)
                .collect();
            Ok(Presence {
                fans: (1..=chip.fans)
                    .filter(|n| fan_on(*n) && (!parts.gpio_pins || pinned_fan(*n)))
                    .collect(),
                outputs,
                maybe: Vec::new(),
                refused,
                commands: Vec::new(),
            })
        }
        Layout::Ec if chips_6687r(found) => ec_presence_r(io, found, board),
        Layout::Ec => {
            let base = found.base;
            let mut p = Presence::default();
            for n in 0..chip.fans {
                if regs::ec_read(io, base, ec::FAN_PRESENT + u16::from(n))? & 0x80 != 0 {
                    p.fans.push(n + 1);
                }
            }
            for n in 0..chip.outputs {
                if regs::ec_read(io, base, ec::OUT_PRESENT + u16::from(n))? & 0x80 != 0 {
                    p.outputs.push(n + 1);
                }
            }
            Ok(p)
        }
        Layout::Fintek => Ok(Presence {
            fans: all(chip.fans),
            ..Presence::default()
        }),
        Layout::ClassicOld | Layout::FintekNamed => Ok(Presence::default()),
    }
}

/// The NCT6687D-R, whose headers are read by 4.3's channel table.
fn chips_6687r(found: &Found) -> bool {
    found.chip.name == "NCT6687D-R"
}

/// The boards LHM reads System Fan 7 on (4.3).
const FAN7_BOARDS: [&str; 2] = ["X870E CARBON WIFI", "X870E GODLIKE"];

/// Open question 51: the NCT6687D-R's headers by 4.3's channel table. CPU Fan,
/// Pump Fan, Chipset Fan and EZ-Connect Fan (channels 0 to 3) by their output's
/// presence bit; System Fans 6 to 1 (channels 10 to 15) by their fan input's;
/// System Fan 7 (channel 9) only on the two boards LHM names, and then by its fan
/// input's bit too. Fan inputs and outputs are the same channels here.
fn ec_presence_r(io: &mut Io<'_>, found: &Found, board: &super::BoardName) -> LpcResult<Presence> {
    let base = found.base;
    let product = board.product.to_ascii_uppercase();
    let fan7 = FAN7_BOARDS.iter().any(|b| product.contains(b));
    let mut p = Presence::default();
    for n in [0u8, 1, 2, 3, 9, 10, 11, 12, 13, 14, 15] {
        let reg = match n {
            0..=3 => ec::OUT_PRESENT + u16::from(n),
            9 if !fan7 => continue,
            _ => ec::FAN_PRESENT + u16::from(n),
        };
        if regs::ec_read(io, base, reg)? & 0x80 != 0 {
            p.fans.push(n + 1);
            p.outputs.push(n + 1);
        }
    }
    Ok(p)
}

/// One round of `found`, whose fans and outputs are `presence`.
pub(crate) fn round(
    io: &mut Io<'_>,
    found: &Found,
    presence: &Presence,
    board: &super::BoardName,
) -> LpcResult<Round> {
    match found.chip.layout {
        Layout::Classic => classic(io, found, presence),
        Layout::Ite => ite_round(io, found, presence, board),
        Layout::Ec => ec_round(io, found, presence, board),
        Layout::Fintek => fintek_round(io, found),
        Layout::ClassicOld | Layout::FintekNamed => Ok(Round::default()),
    }
}

fn classic(io: &mut Io<'_>, found: &Found, presence: &Presence) -> LpcResult<Round> {
    let base = found.base;
    let chip = &found.chip;
    // Checked on the NCT6701D too (open question 21).
    let vendor = regs::nct_vendor(io, base)?;
    if vendor != nct::VENDOR {
        return Err(LpcError::Wrong(format!(
            "the hardware monitor's vendor id reads 0x{vendor:04X}, not 0x5CA3"
        )));
    }
    let mut r = Round::default();
    let read = |io: &mut Io<'_>, a: u16| regs::nct_read(io, base, a);
    for &n in &presence.fans {
        let i = usize::from(n) - 1;
        let (high, low) = (read(io, nct::SPEED[i])?, read(io, nct::SPEED[i] + 1)?);
        let rpm = match regs::nct_speed(high, low) {
            Some(rpm) => Some(rpm),
            None => {
                let c = nct::COUNT[i];
                regs::nct_count(read(io, c)?, read(io, c + 1)?)
            }
        };
        r.fans.push(FanRead { n, rpm });
    }
    for &n in &presence.outputs {
        let i = usize::from(n) - 1;
        let mode = read(io, nct::MODE[i])?;
        let now = read(io, nct::DUTY_NOW[i])?;
        r.outputs.push(OutRead {
            n,
            now: Some(now),
            mode: Some(mode),
            manual: Some(mode & nct::MODE_FIELD == 0),
            command: None,
        });
    }
    if chip.temps != Temps::None {
        r.temps = classic_temps(io, found)?;
    }
    let battery = read(io, nct::BATTERY)? & 1 != 0;
    r.battery_live = Some(battery);
    for (i, &(reg, scale, label)) in nct::VOLTS.iter().enumerate() {
        if i == nct::BATTERY_INPUT && !battery {
            continue;
        }
        let scale = if (9..=11).contains(&i) && chip.wide_volts {
            16.0
        } else {
            scale
        };
        let raw = read(io, reg)?;
        r.volts
            .push(volt(i, label, f64::from(raw) * scale / 1000.0));
    }
    if chip.extra_volts {
        for (j, &(reg, scale)) in nct::EXTRA_VOLTS.iter().enumerate() {
            let raw = read(io, reg)?;
            r.volts
                .push(volt(15 + j, "", f64::from(raw) * scale / 1000.0));
        }
    }
    r.header1_dc = Some(read(io, nct::OUTPUT_TYPE)? & 1 != 0);
    Ok(r)
}

fn volt(i: usize, label: &str, value: f64) -> Value {
    Value {
        key: format!("in{i}"),
        label: if label.is_empty() {
            format!("in{i}")
        } else {
            format!("{label} (in{i})")
        },
        value,
    }
}

/// The temperatures of 4.1.5: the NCT6701D's own registers first, then the
/// slots (each source once, −55 to 125 °C), then the direct registers of
/// sources no slot showed (0 < t ≤ 125).
fn classic_temps(io: &mut Io<'_>, found: &Found) -> LpcResult<Vec<Value>> {
    let base = found.base;
    let chip = &found.chip;
    let read = |io: &mut Io<'_>, a: u16| regs::nct_read(io, base, a);
    let mut out = Vec::new();
    if chip.temps == Temps::Nct6701 {
        for &(reg, key, label) in &nct::NCT6701_EXTRA {
            let raw = read(io, reg)?;
            let t = regs::signed(raw);
            if !regs::nct6701_none(raw) && t > 0.0 && t <= 125.0 {
                out.push(Value {
                    key: key.into(),
                    label: label.into(),
                    value: t,
                });
            }
        }
    }
    let mut seen = BTreeSet::new();
    for (i, slot) in nct::SLOTS.iter().enumerate() {
        if chip.temps == Temps::Nct6701 && i == nct::TSENSOR_SLOT {
            continue;
        }
        let code = read(io, slot.select)? & 0x1F;
        let raw = read(io, slot.value)?;
        let half = match slot.half {
            Some((reg, bit)) => read(io, reg)? >> bit & 1 != 0,
            None => false,
        };
        let t = regs::nct_slot_temp(raw, half);
        if !(-55.0..=125.0).contains(&t) || !seen.insert(code) {
            continue;
        }
        let (key, label) = source_name(code);
        out.push(Value {
            key,
            label,
            value: t,
        });
    }
    for &(reg, code) in &nct::DIRECT {
        if seen.contains(&code) {
            continue;
        }
        if chip.temps == Temps::TableNoCalibrated && nct::CALIBRATED.contains(&reg) {
            continue;
        }
        let raw = read(io, reg)?;
        if chip.nct6701 && regs::nct6701_none(raw) {
            continue;
        }
        let t = regs::signed(raw);
        if t > 0.0 && t <= 125.0 {
            seen.insert(code);
            let (key, label) = source_name(code);
            out.push(Value {
                key,
                label,
                value: t,
            });
        }
    }
    Ok(out)
}

fn ite_round(
    io: &mut Io<'_>,
    found: &Found,
    presence: &Presence,
    board: &super::BoardName,
) -> LpcResult<Round> {
    let base = found.base;
    let chip = &found.chip;
    let Some(parts) = chip.ite else {
        return Err(LpcError::Wrong("ITE chip without its details".into()));
    };
    regs::ite_bank0(io, base, &parts)?;
    let read = |io: &mut Io<'_>, reg: u8| regs::ite_read(io, base, reg, &parts);
    let vendor = read(io, ite::VENDOR)?;
    if vendor != 0x90 && vendor != 0x7F {
        return Err(LpcError::Wrong(format!(
            "the environment controller's vendor id reads 0x{vendor:02X}, not 0x90"
        )));
    }
    let mut r = Round::default();
    let old_counters = found.version.is_some_and(|v| v < parts.counters16_from);
    for &n in &presence.fans {
        if old_counters {
            break;
        }
        let (low, high) = match n {
            1..=5 => ite::COUNTS[usize::from(n) - 1],
            _ => parts.fan6,
        };
        let (l, h) = (read(io, low)?, read(io, high)?);
        r.fans.push(FanRead {
            n,
            rpm: regs::ite_rpm(h, l),
        });
    }
    for &n in &presence.outputs {
        let i = usize::from(n) - 1;
        let control = read(io, parts.control[i])?;
        let manual = control & ite::AUTOMATIC == 0;
        let now = if parts.duty8 && manual {
            Some(read(io, super::chips::ITE_DUTY[i])?)
        } else {
            None
        };
        r.outputs.push(OutRead {
            n,
            now,
            mode: Some(control),
            manual: Some(manual),
            command: None,
        });
    }
    let temps = if parts.six_temps { 6 } else { 3 };
    for (i, &reg) in ite::TEMPS.iter().take(temps).enumerate() {
        let t = regs::signed(read(io, reg)?);
        if t > 0.0 && t < 127.0 {
            let label = headers::ite_temp_label(chip.name, parts.second, board, i)
                .map_or_else(|| format!("Temperature {}", i + 1), str::to_string);
            r.temps.push(Value {
                key: format!("temp{}", i + 1),
                label,
                value: t,
            });
        }
    }
    if parts.gain_mv > 0.0 {
        for (i, &reg) in ite::VOLTS.iter().enumerate() {
            let raw = read(io, reg)?;
            r.volts
                .push(volt(i, "", f64::from(raw) * parts.gain_mv / 1000.0));
        }
    }
    Ok(r)
}

fn ec_round(
    io: &mut Io<'_>,
    found: &Found,
    presence: &Presence,
    board: &super::BoardName,
) -> LpcResult<Round> {
    let base = found.base;
    let mut r = Round::default();
    for &n in &presence.fans {
        let (high, low) = regs::ec_word(io, base, ec::SPEED + 2 * u16::from(n - 1))?;
        r.fans.push(FanRead {
            n,
            rpm: Some(regs::ec_rpm(high, low)),
        });
    }
    let manual = regs::ec_read(io, base, ec::MANUAL)?;
    // Channels 8 to 15 have their manual bits in 0x80F (4.3).
    let manual_high = if presence.outputs.iter().any(|&n| n > 8) {
        Some(regs::ec_read(io, base, ec::MANUAL_HIGH)?)
    } else {
        None
    };
    for &n in &presence.outputs {
        let channel = n - 1;
        let now = match ec::now_of(channel) {
            Some(reg) => Some(regs::ec_read(io, base, reg)?),
            None => None,
        };
        let (reg, bit) = ec::manual_of(channel);
        let byte = if reg == ec::MANUAL {
            Some(manual)
        } else {
            manual_high
        };
        let command = match ec::command_of(channel) {
            Some(reg) if presence.commands.contains(&n) => Some(regs::ec_read(io, base, reg)?),
            _ => None,
        };
        r.outputs.push(OutRead {
            n,
            now,
            mode: None,
            manual: byte.map(|b| b & bit != 0),
            command,
        });
    }
    if !presence.commands.is_empty() {
        r.ec_status = Some(regs::ec_read(io, base, ec::STATUS)?);
    }
    // Monitoring values 0 to 6, the ones the sources label (4.2, 4.3). Values
    // outside -55 to 125 °C aren't shown (Candela's choice, as for the classic
    // layout's slots).
    for n in 0..7u16 {
        let (high, low) = regs::ec_word(io, base, ec::MONITOR + 2 * n)?;
        let t = regs::ec_temp(high, low);
        if (-55.0..=125.0).contains(&t) {
            let label = headers::ec_temp_label(found.chip.name, board, usize::from(n))
                .map_or_else(|| format!("Temperature {}", n + 1), str::to_string);
            r.temps.push(Value {
                key: format!("temp{}", n + 1),
                label,
                value: t,
            });
        }
    }
    let mut input = 0;
    for w in 0..16u16 {
        let address = ec::VOLTS + 2 * w;
        if address == 0x132 || address == 0x134 {
            continue;
        }
        let (high, low) = regs::ec_word(io, base, address)?;
        r.volts.push(volt(input, "", regs::ec_volts(high, low)));
        input += 1;
    }
    Ok(r)
}

fn fintek_round(io: &mut Io<'_>, found: &Found) -> LpcResult<Round> {
    let base = found.base;
    let chip = &found.chip;
    let mut r = Round::default();
    for n in 0..chip.fans {
        let reg = 0xA0 + 16 * n;
        let (high, low) = (
            regs::fintek_read(io, base, reg)?,
            regs::fintek_read(io, base, reg + 1)?,
        );
        r.fans.push(FanRead {
            n: n + 1,
            rpm: regs::fintek_rpm(high, low),
        });
    }
    for i in 0..chip.fintek_temps {
        let t = regs::signed(regs::fintek_read(io, base, 0x72 + 2 * i)?);
        if t > 0.0 && t < 127.0 {
            r.temps.push(Value {
                key: format!("temp{}", i + 1),
                label: format!("Temperature {}", i + 1),
                value: t,
            });
        }
    }
    for i in 0..9u8 {
        if i == 6 && chip.name == "F71808E" {
            continue;
        }
        let raw = regs::fintek_read(io, base, 0x20 + i)?;
        r.volts
            .push(volt(usize::from(i), "", f64::from(raw) * 8.0 / 1000.0));
    }
    Ok(r)
}

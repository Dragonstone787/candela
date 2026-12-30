//! AMD graphics cards on Linux through the amdgpu driver's overdrive table, the
//! file `pp_od_clk_voltage` in the card's sysfs folder
//! (docs/protocols/gpu-undervolt-interfaces.md 3.3, 4.4, 7.3). Experimental:
//! written from the description and never run on a real card, so its changes are
//! only allowed while experimental drivers are on.
//!
//! - **What it changes**: the core voltage offset (`vo`, RDNA 2 and newer; never
//!   above 0, for any goal), the maximum core clock (`s 1`, RDNA 1 to 3) or the
//!   core clock offset (`s`, RDNA 4), and the maximum memory clock (`m 1`, RDNA 2
//!   and 3), each only within the range the kernel prints (`OD_RANGE`). Raising a
//!   clock is what the automatic tuning's "Faster" goal does (description 11.1);
//!   the guard keeps "Efficient" and "Balanced" at or below stock. The memory is
//!   shown as an offset from its stock maximum, as ADLX shows it on Windows. Each
//!   command is one write ending in a newline, then the commit `c`. Nothing else:
//!   no curve points (`vc`), no power-play table, no kernel option (description
//!   11).
//! - **Raises by hand**: this backend can't tell a "Faster" result applied on
//!   the Performance page from a value typed there, so a raise within
//!   `OD_RANGE` is possible by hand too (as the NVIDIA and ADLX offsets are);
//!   whether it should be is open question 12 of the description.
//! - **What it reads**: the table's sections (`OD_SCLK`, `OD_SCLK_OFFSET`,
//!   `OD_MCLK`, `OD_VDDGFX_OFFSET`, `OD_VDDC_CURVE`, `OD_RANGE`), whose set
//!   tells the generation; the live values from the card's hwmon folder.
//! - **Stock**: the voltage and clock offsets are 0 at stock; the kernel states no
//!   stock maximum core or memory clock, so the one read first in this boot of
//!   the PC counts as stock (description 10: "recorded at start"). It is kept on
//!   disk for the boot ([`book`]), so a restart of Candela in the same boot never
//!   takes a value Candela wrote itself for stock (the kernel keeps written
//!   values until reboot). Two better sources win over that first reading: the
//!   table read right after AMD's reset (`r`, `c`: the kernel's own stock,
//!   description 10), and the stock in Candela's own records (the automatic
//!   tuning's crash journal, `GpuBackend::known_stock`). RDNA 2 prints no range for its
//!   voltage offset: Candela allows down to -100 mV there (8.3, a guess, not
//!   from a source).
//! - **Performance level**: if the kernel refuses a table write while the level
//!   (`power_dpm_force_performance_level`) is `auto`, Candela sets `manual`, tries
//!   once more, and puts `auto` back once the values are at stock again (3.3).
//!   That it set `manual` is kept for the boot too, so `auto` still goes back
//!   after the service closed idle drivers or Candela restarted.
//! - **A commit that fails**: a command the kernel took stays staged when its
//!   commit `c` fails, and the next commit would apply it. Until a commit goes
//!   through, every command is sent with the other values the card had (as read
//!   before the failed one) staged again explicitly (open question 14.18).
//! - **One RX 7900 XTX form** (curve points but no voltage offset, description
//!   4.4) is left alone whole: nothing is written to it.
//! - Without the overdrive bit (`0x4000` in `amdgpu.ppfeaturemask`) the file is
//!   missing: the values are greyed out and the reason says so; Candela never
//!   changes the kernel option.
//! - Changes need root; reading needs none.

use crate::model::{Control, Range, Unit};

#[cfg(target_os = "linux")]
mod backend;
#[cfg(target_os = "linux")]
pub(crate) mod book;
#[cfg(target_os = "linux")]
pub(crate) use backend::AmdOdBackend;

/// The overdrive table's file in the card's `device` folder.
pub const OD_FILE: &str = "pp_od_clk_voltage";
/// The performance level's file in the same folder.
pub const LEVEL_FILE: &str = "power_dpm_force_performance_level";
/// Where RDNA 2 has no printed range, the lowest voltage offset Candela allows
/// (description 8.3: a bound of its own, not from a source).
pub const RDNA2_VOLT_FLOOR_MV: f64 = -100.0;

/// The overdrive table as the kernel prints it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OdTable {
    /// `OD_SCLK`: the lowest and highest core clock (RDNA 1 to 3).
    pub sclk: Option<(f64, f64)>,
    /// `OD_SCLK_OFFSET`: the core clock offset (RDNA 4).
    pub sclk_offset: Option<f64>,
    /// `OD_MCLK` level 1: the highest memory clock.
    pub mclk: Option<f64>,
    /// `OD_VDDGFX_OFFSET`: the core voltage offset (RDNA 2 and newer).
    pub vddgfx_offset: Option<f64>,
    /// `OD_VDDC_CURVE`: curve points (RDNA 1, and one odd RDNA 3 form): not changed.
    pub curve: bool,
    /// How many curve points the table prints (three on RDNA 1).
    pub curve_points: usize,
    /// `OD_RANGE` has a plain `VDDC_CURVE` line (the odd RDNA 3 form), not
    /// RDNA 1's `VDDC_CURVE_SCLK[i]` and `VDDC_CURVE_VOLT[i]`.
    pub curve_range: bool,
    /// `OD_RANGE` lines.
    pub range_sclk: Option<(f64, f64)>,
    pub range_sclk_offset: Option<(f64, f64)>,
    pub range_vddgfx_offset: Option<(f64, f64)>,
    pub range_mclk: Option<(f64, f64)>,
}

/// A number with a unit stuck to it (`2314Mhz`, `-10mV`, `-450mv`).
fn number(word: &str) -> Option<f64> {
    let digits = word.trim().trim_end_matches(|c: char| c.is_ascii_alphabetic());
    digits.parse().ok()
}

/// The two numbers after a label (`SCLK: 500Mhz 2600Mhz`).
fn pair(rest: &str) -> Option<(f64, f64)> {
    let mut w = rest.split_whitespace().filter_map(number);
    Some((w.next()?, w.next()?))
}

/// Reads the table's text. Unknown sections and lines are left out; spellings
/// of units vary and lines may carry long runs of spaces (description 4.4).
pub fn parse(text: &str) -> OdTable {
    let mut t = OdTable::default();
    let mut section = "";
    let (mut lo, mut hi) = (None, None);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("OD_") && line.ends_with(':') {
            section = line.trim_end_matches(':');
            if section == "OD_VDDC_CURVE" {
                t.curve = true;
            }
            continue;
        }
        match section {
            "OD_SCLK" => {
                if let Some(v) = line.strip_prefix("0:") {
                    lo = number(v);
                } else if let Some(v) = line.strip_prefix("1:") {
                    hi = number(v);
                }
            }
            "OD_SCLK_OFFSET" => t.sclk_offset = number(line).or(t.sclk_offset),
            "OD_MCLK" => {
                if let Some(v) = line.strip_prefix("1:") {
                    t.mclk = number(v);
                }
            }
            "OD_VDDGFX_OFFSET" => t.vddgfx_offset = number(line).or(t.vddgfx_offset),
            "OD_VDDC_CURVE" => {
                if line.split_once(':').is_some_and(|(n, _)| n.trim().parse::<u32>().is_ok()) {
                    t.curve_points += 1;
                }
            }
            "OD_RANGE" => {
                let Some((label, rest)) = line.split_once(':') else {
                    continue;
                };
                match label.trim() {
                    "SCLK" => t.range_sclk = pair(rest),
                    "SCLK_OFFSET" => t.range_sclk_offset = pair(rest),
                    "VDDGFX_OFFSET" => t.range_vddgfx_offset = pair(rest),
                    "MCLK" => t.range_mclk = pair(rest),
                    "VDDC_CURVE" => t.curve_range = true,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if let (Some(a), Some(b)) = (lo, hi) {
        t.sclk = Some((a, b));
    }
    t
}

/// One command to the table.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum OdCommand {
    /// `vo <mV>`: the core voltage offset, never above 0.
    VoltOffset(i32),
    /// `s 1 <MHz>`: the highest core clock (RDNA 1 to 3), within `OD_RANGE`.
    MaxClock(u32),
    /// `s <MHz>`: the core clock offset (RDNA 4), within `OD_RANGE`.
    ClockOffset(i32),
    /// `m 1 <MHz>`: the highest memory clock (RDNA 2 and 3), within `OD_RANGE`.
    MemMaxClock(u32),
    /// `c`: commit what was written.
    Commit,
}

/// Why nothing is written to the odd RX 7900 XTX form (description 4.4).
pub const ODD_FORM: &str = "This card's overdrive table has curve points and no voltage offset, a form only one RX 7900 XTX sample shows and that isn't explained: Candela changes nothing on it";

/// The odd RX 7900 XTX form (description 4.4: "treat that form as
/// unsupported"): curve points but no voltage offset, and more points than
/// RDNA 1's three or a plain curve range line.
pub fn odd_form(t: &OdTable) -> bool {
    t.curve && t.vddgfx_offset.is_none() && (t.curve_points > 3 || t.curve_range)
}

/// Whether command `c` may go to a card whose table is `t`: the allow-list's
/// rules for each command (description 11 and 11.1), checked on every command
/// before it goes out. No voltage offset above 0; clocks only within the range
/// the kernel prints; nothing but the commit on the odd form.
pub fn permitted(t: &OdTable, c: OdCommand) -> bool {
    if odd_form(t) {
        return c == OdCommand::Commit;
    }
    let floor = t.range_vddgfx_offset.map_or(RDNA2_VOLT_FLOOR_MV, |r| r.0);
    match c {
        OdCommand::VoltOffset(mv) => t.vddgfx_offset.is_some() && mv <= 0 && f64::from(mv) >= floor,
        OdCommand::MaxClock(mhz) => t.sclk.is_some() && mhz > 0 && within(f64::from(mhz), t.range_sclk),
        OdCommand::ClockOffset(mhz) => t.sclk_offset.is_some() && within(f64::from(mhz), t.range_sclk_offset),
        OdCommand::MemMaxClock(mhz) => memory_writable(t) && mhz > 0 && within(f64::from(mhz), t.range_mclk),
        OdCommand::Commit => true,
    }
}

/// Whether `v` lies within the range the kernel prints.
fn within(v: f64, range: Option<(f64, f64)>) -> bool {
    range.is_some_and(|(lo, hi)| v >= lo && v <= hi)
}

/// The commands that stage again the values table `t` shows, each only where
/// the allow-list takes it: what a command after a failed commit sends along,
/// so the failed command's staged value isn't committed with it.
pub fn restage(t: &OdTable) -> Vec<OdCommand> {
    let mut out = Vec::new();
    if let Some(v) = t.vddgfx_offset {
        out.push(OdCommand::VoltOffset(v as i32));
    }
    if let Some((_, hi)) = t.sclk {
        out.push(OdCommand::MaxClock(hi as u32));
    }
    if let Some(v) = t.sclk_offset {
        out.push(OdCommand::ClockOffset(v as i32));
    }
    if let (true, Some(m)) = (memory_writable(t), t.mclk) {
        out.push(OdCommand::MemMaxClock(m as u32));
    }
    out
}

impl OdCommand {
    /// The bytes of one write, newline included (description 4.4: always sent).
    pub fn text(self) -> String {
        match self {
            OdCommand::VoltOffset(mv) => format!("vo {mv}\n"),
            OdCommand::MaxClock(mhz) => format!("s 1 {mhz}\n"),
            OdCommand::ClockOffset(mhz) => format!("s {mhz}\n"),
            OdCommand::MemMaxClock(mhz) => format!("m 1 {mhz}\n"),
            OdCommand::Commit => "c\n".to_string(),
        }
    }
}

fn clock_offset(current: f64, min: f64, max: f64) -> Control {
    Control::Supported {
        unit: Unit::Mhz,
        range: Range {
            current,
            default: Some(0.0),
            min,
            max,
            step: 1.0,
            unreported: false,
        },
    }
}

/// Why the table can't be used, when the file is missing.
pub const NO_OVERDRIVE: &str = "The kernel's overdrive isn't on for this card: the amdgpu module option ppfeaturemask needs the bit 0x4000 (Candela doesn't change kernel options)";

/// Whether Candela changes this table's memory clock: `m 1` on RDNA 2 and 3
/// (a core clock section and a voltage offset, no curve points) with its range
/// printed. RDNA 4 prints a memory clock too, but whether it takes `m 1` isn't
/// described (open question), so it isn't changed there.
pub fn memory_writable(t: &OdTable) -> bool {
    t.sclk.is_some() && t.vddgfx_offset.is_some() && !t.curve && t.mclk.is_some() && t.range_mclk.is_some()
}

/// The values a table offers: the core voltage offset, the highest core clock,
/// the core clock offset and the memory clock offset (from the stock highest
/// memory clock), each with why not where the card has none. `stock_max` and
/// `stock_mem` are the highest core and memory clocks that count as stock.
pub fn controls(t: Option<&OdTable>, stock_max: Option<f64>, stock_mem: Option<f64>) -> Controls {
    let Some(t) = t else {
        let no = || Control::unsupported(Unit::Mhz, NO_OVERDRIVE);
        return Controls { voltage: Control::unsupported(Unit::Millivolt, NO_OVERDRIVE), max_clock: no(), offset: no(), memory: no() };
    };
    if odd_form(t) {
        let no = || Control::unsupported(Unit::Mhz, ODD_FORM);
        return Controls { voltage: Control::unsupported(Unit::Millivolt, ODD_FORM), max_clock: no(), offset: no(), memory: no() };
    }
    let voltage = match t.vddgfx_offset {
        Some(v) => {
            let (min, max) = t.range_vddgfx_offset.unwrap_or((RDNA2_VOLT_FLOOR_MV, 0.0));
            // Never above 0, whatever the range says.
            let max = max.min(0.0);
            Control::Supported {
                unit: Unit::Millivolt,
                range: Range { current: v, default: Some(0.0), min: min.min(max), max, step: 1.0, unreported: false },
            }
        }
        None if t.curve => Control::unsupported(
            Unit::Millivolt,
            "This card's overdrive uses curve points, which Candela doesn't change (RDNA 1 and older)",
        ),
        None => Control::unsupported(Unit::Millivolt, "This card's overdrive has no voltage offset"),
    };
    let max_clock = match (t.sclk, t.range_sclk) {
        (Some((_, hi)), Some((min, max))) => {
            let stock = stock_max.unwrap_or(hi).clamp(min, max);
            // The kernel's range: above stock only for "Faster" (description
            // 11.1), which the guard checks.
            Control::Supported {
                unit: Unit::Mhz,
                range: Range { current: hi, default: Some(stock), min, max, step: 1.0, unreported: false },
            }
        }
        _ if t.sclk_offset.is_some() => {
            Control::unsupported(Unit::Mhz, "This card moves its clocks by an offset instead (core clock offset)")
        }
        _ => Control::unsupported(Unit::Mhz, "This card's overdrive has no core clock limit"),
    };
    let offset = match (t.sclk_offset, t.range_sclk_offset) {
        // The kernel's range: above 0 only for "Faster" (description 11.1).
        (Some(v), Some((min, max))) => clock_offset(v, min.min(0.0), max.max(0.0)),
        (Some(_), None) => Control::unsupported(Unit::Mhz, "The kernel prints no range for the core clock offset"),
        _ if t.sclk.is_some() => {
            Control::unsupported(Unit::Mhz, "This card sets a highest core clock instead (core clock limit)")
        }
        _ => Control::unsupported(Unit::Mhz, "This card's overdrive has no core clock offset"),
    };
    let memory = match (t.mclk, t.range_mclk) {
        (Some(hi), Some((min, max))) if memory_writable(t) => {
            let stock = stock_mem.unwrap_or(hi).clamp(min, max);
            clock_offset(hi - stock, min - stock, max - stock)
        }
        _ if t.mclk.is_some() && t.sclk_offset.is_some() => Control::unsupported(
            Unit::Mhz,
            "Candela doesn't change the memory clock of RDNA 4 cards on Linux yet (not described)",
        ),
        _ => Control::unsupported(Unit::Mhz, "This card's overdrive has no memory clock Candela changes"),
    };
    Controls { voltage, max_clock, offset, memory }
}

/// The values a table offers ([`controls`]).
pub struct Controls {
    pub voltage: Control,
    pub max_clock: Control,
    pub offset: Control,
    pub memory: Control,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RDNA 3 (RX 7800 XT), as description 4.4 samples it.
    pub(crate) const RDNA3: &str = "OD_SCLK:\n0: 500Mhz\n1: 2430Mhz\nOD_MCLK:\n0: 97Mhz\n1: 1219MHz\nOD_VDDGFX_OFFSET:\n0mV\nOD_RANGE:\nSCLK:     500Mhz       3000Mhz\nMCLK:      97Mhz       1500Mhz\nVDDGFX_OFFSET:    -450mv          0mv\n";
    /// RDNA 2 (RX 6900 XT): no range for the voltage offset.
    const RDNA2: &str = "OD_SCLK:\n0: 500Mhz\n1: 2314Mhz\nOD_MCLK:\n0: 97Mhz\n1: 1000MHz\nOD_VDDGFX_OFFSET:\n-10mV\nOD_RANGE:\nSCLK:     500Mhz       2600Mhz\nMCLK:     674Mhz       1075Mhz\n";
    /// RDNA 4 (RX 9070 XT).
    const RDNA4: &str = "OD_SCLK_OFFSET:\n0Mhz\nOD_MCLK:\n0: 97Mhz\n1: 1258MHz\nOD_VDDGFX_OFFSET:\n0mV\nOD_RANGE:\nSCLK_OFFSET:    -500Mhz       1000Mhz\nMCLK:      97Mhz       1500Mhz\nVDDGFX_OFFSET:    -200mv          0mv\n";
    /// RDNA 1 (RX 5700 XT): curve points only.
    const RDNA1: &str = "OD_SCLK:\n0: 800Mhz\n1: 2100Mhz\nOD_MCLK:\n1: 875MHz\nOD_VDDC_CURVE:\n0: 800MHz 711mV\n1: 1450MHz 801mV\n2: 2100MHz 1191mV\nOD_RANGE:\nSCLK:     800Mhz       2150Mhz\nMCLK:     625Mhz        950Mhz\nVDDC_CURVE_SCLK[0]:     800Mhz       2150Mhz\nVDDC_CURVE_VOLT[0]:     750mV        1200mV\n";

    #[test]
    fn golden_commands() {
        // G10: voltage offset -50 mV, then the commit.
        assert_eq!(OdCommand::VoltOffset(-50).text().as_bytes(), [0x76, 0x6F, 0x20, 0x2D, 0x35, 0x30, 0x0A]);
        assert_eq!(OdCommand::Commit.text().as_bytes(), [0x63, 0x0A]);
        // G11: RDNA 3 highest clock 2400 MHz.
        assert_eq!(OdCommand::MaxClock(2400).text().as_bytes(), [0x73, 0x20, 0x31, 0x20, 0x32, 0x34, 0x30, 0x30, 0x0A]);
        // G12: RDNA 4 clock offset -100 MHz.
        assert_eq!(OdCommand::ClockOffset(-100).text().as_bytes(), [0x73, 0x20, 0x2D, 0x31, 0x30, 0x30, 0x0A]);
        // No golden packet for `m 1` (description 13); its text as 4.4 has it:
        // `m 1 <MHz>` and the newline.
        assert_eq!(OdCommand::MemMaxClock(1250).text(), "m 1 1250\n");
    }

    #[test]
    fn reads_each_generation() {
        let t = parse(RDNA3);
        assert_eq!(t.sclk, Some((500.0, 2430.0)));
        assert_eq!(t.vddgfx_offset, Some(0.0));
        assert_eq!(t.range_sclk, Some((500.0, 3000.0)));
        assert_eq!(t.range_vddgfx_offset, Some((-450.0, 0.0)));
        assert!(!t.curve && t.sclk_offset.is_none());
        assert_eq!((t.mclk, t.range_mclk), (Some(1219.0), Some((97.0, 1500.0))));
        assert!(memory_writable(&t));
        // G14: the read-back after G10 on RDNA 3.
        let after = parse(&RDNA3.replace("\n0mV\n", "\n-50mV\n"));
        assert_eq!(after.vddgfx_offset, Some(-50.0));
        let t = parse(RDNA2);
        assert_eq!((t.vddgfx_offset, t.range_vddgfx_offset), (Some(-10.0), None));
        let t = parse(RDNA4);
        assert_eq!((t.sclk_offset, t.range_sclk_offset), (Some(0.0), Some((-500.0, 1000.0))));
        assert_eq!(t.range_vddgfx_offset, Some((-200.0, 0.0)));
        assert!(t.sclk.is_none());
        let t = parse(RDNA1);
        assert!(t.curve && t.vddgfx_offset.is_none());
        // Spaces around lines and headers.
        let spaced = parse("   OD_VDDGFX_OFFSET:   \n      -25mV        \n");
        assert_eq!(spaced.vddgfx_offset, Some(-25.0));
    }

    #[test]
    fn controls_follow_the_generation() {
        let c = controls(Some(&parse(RDNA3)), None, None);
        let r = c.voltage.range().unwrap();
        assert_eq!((r.current, r.default, r.min, r.max), (0.0, Some(0.0), -450.0, 0.0));
        assert_eq!(c.voltage.unit(), Unit::Millivolt);
        let r = c.max_clock.range().unwrap();
        // The kernel's range, up to 3000 MHz: above stock only for "Faster"
        // (description 11.1), which the guard checks.
        assert_eq!((r.current, r.default, r.min, r.max), (2430.0, Some(2430.0), 500.0, 3000.0));
        assert!(c.offset.range().is_none());
        // The memory as an offset from its stock maximum, within MCLK's range.
        let r = c.memory.range().unwrap();
        assert_eq!((r.current, r.default, r.min, r.max), (0.0, Some(0.0), 97.0 - 1219.0, 1500.0 - 1219.0));
        // The stock clocks as read first, while other values are set now.
        let raised = RDNA3.replace("1: 2430Mhz", "1: 2300Mhz").replace("1: 1219MHz", "1: 1250MHz");
        let c = controls(Some(&parse(&raised)), Some(2430.0), Some(1219.0));
        let r = c.max_clock.range().unwrap();
        assert_eq!((r.current, r.default), (2300.0, Some(2430.0)));
        assert_eq!(c.memory.range().unwrap().current, 31.0);
        // RDNA 2: Candela's own floor; its memory too.
        let c = controls(Some(&parse(RDNA2)), None, None);
        assert_eq!(c.voltage.range().unwrap().min, RDNA2_VOLT_FLOOR_MV);
        assert_eq!(c.memory.range().unwrap().max, 1075.0 - 1000.0);
        // RDNA 4: an offset, no limit; the memory isn't changed (not described).
        let c = controls(Some(&parse(RDNA4)), None, None);
        assert_eq!(c.voltage.range().unwrap().min, -200.0);
        assert!(c.max_clock.range().is_none());
        let r = c.offset.range().unwrap();
        assert_eq!((r.min, r.max, r.default), (-500.0, 1000.0, Some(0.0)));
        assert_eq!(c.offset.unit(), Unit::Mhz);
        assert!(matches!(&c.memory, Control::Unsupported { reason, .. } if reason.contains("RDNA 4")));
        // RDNA 1: curve points are left alone, and its memory with them.
        let c = controls(Some(&parse(RDNA1)), None, None);
        assert!(matches!(&c.voltage, Control::Unsupported { reason, .. } if reason.contains("curve points")));
        assert!(c.memory.range().is_none());
        // No file: the overdrive bit is off.
        let c = controls(None, None, None);
        for c in [c.voltage, c.max_clock, c.offset, c.memory] {
            assert!(matches!(c, Control::Unsupported { reason, .. } if reason.contains("0x4000")));
        }
        // A voltage range that reaches above 0 is cut at 0, whatever the goal.
        let c = controls(Some(&parse(&RDNA3.replace("-450mv          0mv", "-450mv 50mv"))), None, None);
        assert_eq!(c.voltage.range().unwrap().max, 0.0);
    }

    /// The odd RX 7900 XTX form (description 4.4): six curve points, a plain
    /// curve range, no voltage offset. Nothing on it is writable; RDNA 1's
    /// three points aren't that form.
    #[test]
    fn the_odd_form_is_unsupported_whole() {
        let odd = "OD_SCLK:\n0: 500Mhz\n1: 2500Mhz\nOD_MCLK:\n0: 97Mhz\n1: 1250MHz\nOD_VDDC_CURVE:\n0: 0mv\n1: 0mv\n2: 0mv\n3: 0mv\n4: 0mv\n5: 0mv\nOD_RANGE:\nSCLK:     500Mhz       3000Mhz\nMCLK:      97Mhz       1500Mhz\nVDDC_CURVE:    -450mv          0mv\n";
        let t = parse(odd);
        assert_eq!((t.curve, t.curve_points, t.curve_range), (true, 6, true));
        assert!(odd_form(&t));
        let c = controls(Some(&t), None, None);
        for c in [&c.voltage, &c.max_clock, &c.offset, &c.memory] {
            assert!(matches!(c, Control::Unsupported { reason, .. } if reason == ODD_FORM), "{c:?}");
        }
        for cmd in [OdCommand::MaxClock(2400), OdCommand::VoltOffset(-10), OdCommand::MemMaxClock(1250)] {
            assert!(!permitted(&t, cmd), "{cmd:?}");
        }
        // Either sign alone marks it.
        assert!(odd_form(&parse(&odd.replace("VDDC_CURVE:    -450mv          0mv\n", ""))));
        assert!(odd_form(&parse(&odd.replace("3: 0mv\n4: 0mv\n5: 0mv\n", ""))));
        let rdna1 = parse(RDNA1);
        assert_eq!((rdna1.curve_points, rdna1.curve_range), (3, false));
        assert!(!odd_form(&rdna1));
        assert!(controls(Some(&rdna1), None, None).max_clock.range().is_some());
    }

    /// What a command after a failed commit stages again: the values the
    /// table shows, each command one the allow-list takes on that table.
    #[test]
    fn restage_is_the_table_as_read() {
        let t = parse(&RDNA3.replace("\n0mV\n", "\n-50mV\n"));
        let again = restage(&t);
        assert_eq!(again, [OdCommand::VoltOffset(-50), OdCommand::MaxClock(2430), OdCommand::MemMaxClock(1219)]);
        assert!(again.iter().all(|c| permitted(&t, *c)));
        assert_eq!(restage(&parse(RDNA4)), [OdCommand::VoltOffset(0), OdCommand::ClockOffset(0)]);
    }
}

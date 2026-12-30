//! ASUS Power Detector+ on ROG Astral graphics cards, read through the card's
//! I²C port ([`candela_smbus::asus_power`]): each 12V-2x6 pin's voltage, current
//! and power, the connector's totals and busiest pin, the total power and input
//! voltage as GPU Tweak III counts them, the eight board temperatures by name
//! (`board_w0` to `board_w7`, named by their side of the thermal map; which
//! sensor on the board each is isn't known, see [`asus_power::BOARD_WORDS`]) and the four sides of GPU Tweak III's thermal map
//! made from them. Ids: `asus_power/pci-1-0-0/pin3_current`, keyed by the card's PCI
//! address like Windows' GPU counters.
//!
//! The pins and the total are read once a second, during games too (this isn't
//! lighting: nothing here waits for the lighting); the board temperatures change
//! slowly and are read every [`TEMPS_EVERY`], on chips that have them. Only cards
//! recognised by their PCI subsystem ids are opened, and only chips that identify
//! themselves are read; without one the source isn't created.

use crate::poller::{BlockingSource, Reopened};
use crate::util::reading;
use candela_core::{SensorKind, SensorReading};
use candela_smbus::asus_power::{self, BOARD_TEMPS, PINS, Pin, PowerDetector};
use std::time::{Duration, Instant};

/// How often the board temperatures are read.
const TEMPS_EVERY: Duration = Duration::from_secs(5);
/// The raw board words go to the debug log when one moved by more than this
/// (raw units, tenths of a degree: 1 °C), and at least this often otherwise.
const WORDS_LOG_STEP: u16 = 10;
const WORDS_LOG_EVERY: Duration = Duration::from_secs(60);

/// The cards' ports are opened again after failing for this long: a call into the
/// driver that stalled once (a driver reset) ends the port's bus for good.
const REOPEN_AFTER: Duration = Duration::from_secs(30);

struct Card {
    chip: PowerDetector,
    words: Option<[Option<f64>; BOARD_TEMPS]>,
    map_at: Option<Instant>,
    /// The raw words last written to the debug log, and when.
    logged: Option<([u16; BOARD_TEMPS], Instant)>,
}

/// Whether the raw board words `w`, read at `now`, go to the debug log: the first
/// reading, then when a word moved by more than [`WORDS_LOG_STEP`] since the
/// words last logged, or [`WORDS_LOG_EVERY`] after them.
fn log_words(logged: Option<&([u16; BOARD_TEMPS], Instant)>, w: &[u16; BOARD_TEMPS], now: Instant) -> bool {
    let Some((last, at)) = logged else {
        return true;
    };
    now.saturating_duration_since(*at) >= WORDS_LOG_EVERY
        || last.iter().zip(w).any(|(a, b)| a.abs_diff(*b) > WORDS_LOG_STEP)
}

pub(crate) struct AsusPowerSource {
    cards: Vec<Card>,
    /// Why a recognised card can't be read: the source's error while no card can.
    notes: Vec<String>,
}

impl AsusPowerSource {
    /// The source, opened again when no card could be read for a while.
    pub(crate) fn source() -> Option<Reopened<Self>> {
        let first = Self::open()?;
        // Said once, not at every try: the source's error repeats them.
        for note in &first.notes {
            tracing::info!("ASUS Power Detector+: {note}");
        }
        let source = Reopened::new(
            "ASUS Power Detector+",
            REOPEN_AFTER,
            Ok(first),
            || Self::open().ok_or_else(|| "the card wasn't found again".into()),
        );
        Some(source.waiting_longer())
    }

    /// Opens every recognised card's chip; `None` when this PC has no recognised
    /// card. A card whose port can't be opened, or whose chip doesn't identify,
    /// still makes the source, so its error tells why.
    pub(crate) fn open() -> Option<Self> {
        let found = asus_power::detect();
        for d in &found.detectors {
            let chip = d.chip.map_or_else(String::new, |c| {
                format!(", firmware {:#06x}, features {:#x}", c.version, c.features)
            });
            tracing::info!(
                "ASUS Power Detector+: {} at {}{chip}",
                d.card.name,
                d.location
            );
        }
        if found.detectors.is_empty() && found.notes.is_empty() {
            return None;
        }
        Some(Self {
            notes: found.notes,
            cards: found
                .detectors
                .into_iter()
                .map(|chip| Card {
                    chip,
                    words: None,
                    map_at: None,
                    logged: None,
                })
                .collect(),
        })
    }
}

/// What one card read this round.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Frame {
    pub pins: Option<[Pin; PINS]>,
    /// GPU Tweak III's total power, W.
    pub total_w: Option<f64>,
    /// Register 0x60's eight words in °C, w0 first.
    pub words: Option<[Option<f64>; BOARD_TEMPS]>,
}

/// The readings of one card. `hardware` names it.
pub(crate) fn map_card(key: &str, hardware: &str, frame: &Frame) -> Vec<SensorReading> {
    use SensorKind as K;
    let mut out = Vec::new();
    let mut push = |id: &str, kind: K, label: String, value: f64, unit: &str| {
        out.push(reading(
            format!("asus_power/{key}/{id}"),
            hardware,
            kind,
            label,
            value,
            unit,
        ));
    };
    let Some(pins) = frame.pins.as_ref() else {
        return out;
    };
    for (i, p) in pins.iter().enumerate() {
        let n = i + 1;
        push(
            &format!("pin{n}_current"),
            K::Current,
            format!("Pin {n} current"),
            p.amps,
            "A",
        );
        push(
            &format!("pin{n}_voltage"),
            K::Voltage,
            format!("Pin {n} voltage"),
            p.volts,
            "V",
        );
        push(
            &format!("pin{n}_power"),
            K::Power,
            format!("Pin {n} power"),
            p.watts(),
            "W",
        );
    }
    let t = asus_power::totals(pins);
    push("power", K::Power, "Connector power".into(), t.watts, "W");
    push(
        "current",
        K::Current,
        "Connector current".into(),
        t.amps,
        "A",
    );
    push(
        "current_max",
        K::Current,
        "Highest pin current".into(),
        t.max_amps,
        "A",
    );
    push(
        "imbalance",
        K::Load,
        "Busiest pin above the average".into(),
        t.imbalance_pct,
        "%",
    );
    push(
        "pins_idle",
        K::Other,
        "Pins without current".into(),
        asus_power::idle_pins(pins).len() as f64,
        "",
    );
    push(
        "input_voltage",
        K::Voltage,
        "Input voltage".into(),
        asus_power::input_volts(pins),
        "V",
    );
    if let Some(w) = frame.total_w {
        push(
            "total_power",
            K::Power,
            "Total power (as GPU Tweak III counts)".into(),
            w,
            "W",
        );
    }
    if let Some(words) = frame.words {
        for (i, (w, c)) in asus_power::BOARD_WORDS.iter().zip(words).enumerate() {
            if let Some(c) = c {
                push(&format!("board_w{i}"), K::Temperature, format!("Board: {} (word {i})", w.name), c, "°C");
            }
        }
        let map = asus_power::thermal_map(&words);
        for (id, label, value) in [
            ("thermal_top", "Thermal map: top", map.top),
            ("thermal_left", "Thermal map: left", map.left),
            ("thermal_right", "Thermal map: right", map.right),
            ("thermal_bottom", "Thermal map: bottom", map.bottom),
        ] {
            if let Some(c) = value {
                push(id, K::Temperature, label.into(), c, "°C");
            }
        }
    }
    out
}

impl BlockingSource for AsusPowerSource {
    fn name(&self) -> &str {
        "ASUS Power Detector+"
    }

    fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        if self.cards.is_empty() {
            anyhow::bail!("{}", self.notes.join("; "));
        }
        let mut out = Vec::new();
        let mut error = None;
        for card in &mut self.cards {
            let pins = match card.chip.read_pins() {
                Ok(p) => Some(p),
                Err(e) => {
                    error = Some(format!("{}: {e}", card.chip.card.name));
                    None
                }
            };
            let total_w = pins.and_then(|_| card.chip.read_total().ok());
            let has_map = card.chip.chip.is_some_and(|c| c.thermal_map());
            if has_map && pins.is_some() && card.map_at.is_none_or(|at| at.elapsed() >= TEMPS_EVERY)
            {
                card.map_at = Some(Instant::now());
                card.words = match card.chip.read_board_words() {
                    Ok(w) => {
                        // The raw words, to compare the names with other tools':
                        // the first reading, then only changes and once a minute.
                        let now = Instant::now();
                        if log_words(card.logged.as_ref(), &w, now) {
                            tracing::debug!("ASUS Power Detector+ {}: 0x60 {}", card.chip.card.name, asus_power::words_text(&w));
                            card.logged = Some((w, now));
                        }
                        Some(asus_power::board_temps(&w))
                    }
                    Err(_) => None,
                };
            }
            let hardware = format!("{} Power Detector+", card.chip.card.name);
            let frame = Frame {
                pins,
                total_w,
                words: pins.and(card.words),
            };
            out.extend(map_card(&card.chip.key, &hardware, &frame));
        }
        match error {
            Some(e) if out.is_empty() => anyhow::bail!("{e}"),
            Some(e) => tracing::debug!("ASUS Power Detector+: {e}"),
            None => {}
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_pins_totals_and_the_thermal_map() {
        let mut pins = [Pin {
            volts: 12.1,
            amps: 1.0,
        }; PINS];
        pins[4].amps = 2.0;
        pins[5].volts = 12.05;
        let frame = Frame {
            pins: Some(pins),
            total_w: Some(86.0),
            // w2 and w5 don't read: no right side.
            words: Some([Some(39.0), Some(40.0), None, Some(41.0), Some(41.0), None, Some(36.3), None]),
        };
        let r = map_card(
            "pci-1-0-0",
            "ROG Astral RTX 5090 OC Power Detector+",
            &frame,
        );
        let get = |id: &str| {
            r.iter()
                .find(|x| x.id == format!("asus_power/pci-1-0-0/{id}"))
                .unwrap_or_else(|| panic!("no {id}"))
        };
        let p5 = get("pin5_current");
        assert_eq!(
            (p5.value, p5.kind, p5.label.as_str()),
            (2.0, SensorKind::Current, "Pin 5 current")
        );
        assert_eq!(get("pin1_voltage").value, 12.1);
        assert!((get("pin5_power").value - 24.2).abs() < 1e-9);
        // 4 pins at 1 A and 12.1 V, pin 5 at 2 A, pin 6 at 1 A and 12.05 V.
        assert!((get("power").value - 84.65).abs() < 1e-9);
        assert_eq!(get("current").value, 7.0);
        assert_eq!(get("current_max").value, 2.0);
        assert!((get("imbalance").value - 71.43).abs() < 0.01);
        // GPU Tweak III's input voltage is pin 6's; its total is its own channel.
        assert_eq!(get("input_voltage").value, 12.05);
        assert_eq!(get("total_power").value, 86.0);
        assert_eq!(get("thermal_top").label, "Thermal map: top");
        assert_eq!(get("thermal_top").value, 40.5);
        assert_eq!(get("thermal_left").value, 39.0);
        assert_eq!(get("thermal_bottom").value, 41.0);
        let w0 = get("board_w0");
        assert_eq!((w0.value, w0.kind, w0.label.as_str()), (39.0, SensorKind::Temperature, "Board: Left VRM (word 0)"));
        assert_eq!(get("board_w6").label, "Board: Not on GPU Tweak III's map (word 6)");
        assert!(r.iter().all(|x| x.id != "asus_power/pci-1-0-0/board_w2"));
        assert!(
            r.iter()
                .all(|x| x.id != "asus_power/pci-1-0-0/thermal_right")
        );
        assert!(
            r.iter()
                .all(|x| x.hardware == "ROG Astral RTX 5090 OC Power Detector+")
        );
        assert_eq!(get("pins_idle").value, 0.0, "every pin carries something");
        // 6 pins x 3 + 6 totals + the total power + 5 words + 3 map sides.
        assert_eq!(r.len(), 18 + 6 + 1 + 5 + 3);
    }

    #[test]
    fn board_words_are_logged_first_then_on_a_change_or_once_a_minute() {
        let t0 = Instant::now();
        let w = [390, 400, 0, 410, 410, 0, 363, 0];
        assert!(log_words(None, &w, t0), "the first reading");
        let logged = (w, t0);
        let s = Duration::from_secs;
        assert!(!log_words(Some(&logged), &w, t0 + s(5)), "unchanged, 5 s later");
        let mut small = w;
        small[0] += WORDS_LOG_STEP;
        assert!(!log_words(Some(&logged), &small, t0 + s(10)), "a step of 1 °C");
        let mut big = w;
        big[3] -= WORDS_LOG_STEP + 1;
        assert!(log_words(Some(&logged), &big, t0 + s(10)), "more than 1 °C");
        assert!(log_words(Some(&logged), &w, t0 + WORDS_LOG_EVERY), "a minute later");
    }

    #[test]
    fn without_pins_nothing_is_reported() {
        let frame = Frame {
            pins: None,
            total_w: Some(500.0),
            words: Some([None; BOARD_TEMPS]),
        };
        assert!(map_card("k", "h", &frame).is_empty());
        let r = map_card(
            "k",
            "h",
            &Frame {
                pins: Some([Pin::default(); PINS]),
                ..Frame::default()
            },
        );
        assert!(
            r.iter()
                .all(|x| !x.id.contains("total_power") && !x.id.contains("thermal") && !x.id.contains("board"))
        );
    }
}

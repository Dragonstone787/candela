//! Demo mode's drives (`drives.rs`), network (`network.rs`) and graphics card for the Monitor page: the
//! pretend ROG Astral
//! GeForce RTX 5090 OC (the GPU page's "Demo NVIDIA GPU" at PCI 01:00.0, the
//! lighting's "ROG Astral GeForce RTX 5090 OC") read three ways, as a real one
//! with a WireView on its cable would be: its driver (board power, made-up
//! NVML-style readings), ASUS Power Detector+ (the 12V-2x6 connector's pins) and
//! a WireView Pro II on its power cable. Their power differs a little, as real
//! measurements do: the board's includes the PCIe slot's share, the cable reads
//! a few watts above the connector. A second card of the same model sits at PCI
//! 02:00.0 (the GPU page's "Demo NVIDIA GPU" there), read by its driver only,
//! so two cards that share a name can be seen apart (their slots, `gpu_slots`'
//! `DEMO_SLOTS`) and the WireView waits for the user to say which card's cable
//! it is on. Only with `--demo`; nothing here touches hardware.

mod drives;
mod network;

use candela_core::{SensorKind as K, SensorReading, SensorSource};
use std::time::Instant;

/// The demo card's PCI place, as NVML and Power Detector+ key it.
const CARD: &str = "pci-1-0-0";
/// The second demo card's, of the same model.
const SECOND: &str = "pci-2-0-0";
/// The demo WireView's serial.
const SERIAL: &str = "DEMO0WV2";
const PINS: usize = 6;

/// The demo sources.
pub fn sources() -> Vec<Box<dyn SensorSource>> {
    let start = Instant::now();
    vec![
        Box::new(Demo {
            name: "Demo card (NVML)",
            start,
            read: driver,
        }),
        Box::new(Demo {
            name: "Demo card (ASUS Power Detector+)",
            start,
            read: power_detector,
        }),
        Box::new(Demo {
            name: "Demo card (WireView Pro II)",
            start,
            read: wireview,
        }),
        Box::new(Demo {
            name: "Demo card 2 (NVML)",
            start,
            read: second,
        }),
        Box::new(Demo {
            name: "Demo drives",
            start,
            read: drives::read,
        }),
        Box::new(Demo {
            name: "Demo network",
            start,
            read: network::read,
        }),
    ]
}

struct Demo {
    name: &'static str,
    start: Instant,
    read: fn(&Load) -> Vec<SensorReading>,
}

impl SensorSource for Demo {
    fn name(&self) -> &str {
        self.name
    }

    fn read(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        Ok((self.read)(&Load::at(self.start.elapsed().as_secs_f64())))
    }
}

/// The card's state at a moment: a game that comes and goes every few minutes.
struct Load {
    /// GPU load, %.
    pct: f64,
    /// The whole board's power, W.
    board_w: f64,
    /// Through the 12V-2x6 cable, W (the slot gives the rest).
    cable_w: f64,
    /// A small wobble, -1 to 1.
    wobble: f64,
    /// Seconds since the demo started.
    t: f64,
}

impl Load {
    fn at(t: f64) -> Self {
        let wave = (t / 45.0).sin() * 0.5 + 0.5;
        let wobble = (t * 1.7).sin() * 0.6 + (t * 0.31).cos() * 0.4;
        let pct = (wave * 92.0 + 3.0 + wobble * 2.0).clamp(0.0, 100.0);
        let board_w = 38.0 + pct * 4.6 + wobble * 3.0;
        let cable_w = board_w * 0.955;
        Self {
            pct,
            board_w,
            cable_w,
            wobble,
            t,
        }
    }
}

fn round(v: f64, step: f64) -> f64 {
    (v / step).round() * step
}

fn reading(
    id: String,
    hardware: &str,
    kind: K,
    label: &str,
    value: f64,
    unit: &str,
) -> SensorReading {
    SensorReading::new(id, hardware, kind, label, value).with_unit(unit)
}

/// The driver's readings, as NVML names them.
fn driver(l: &Load) -> Vec<SensorReading> {
    driver_of(CARD, l)
}

/// The second card's driver readings: the same model, its own load (a minute
/// and a half behind the first's game).
fn second(l: &Load) -> Vec<SensorReading> {
    driver_of(SECOND, &Load::at(l.t - 90.0))
}

fn driver_of(card: &str, l: &Load) -> Vec<SensorReading> {
    let hw = "NVIDIA GeForce RTX 5090";
    let r = |id: &str, kind, label: &str, value, unit| {
        reading(format!("nvml/{card}/{id}"), hw, kind, label, value, unit)
    };
    let fan_pct = round(30.0 + l.pct * 0.35, 1.0);
    vec![
        r(
            "temp",
            K::Temperature,
            "GPU core",
            round(38.0 + l.pct * 0.34 + l.wobble * 0.5, 1.0),
            "°C",
        ),
        r("hotspot", K::Temperature, "GPU hot spot", round(46.0 + l.pct * 0.38 + l.wobble * 0.5, 1.0), "°C"),
        r("vram_temp", K::Temperature, "GPU memory", round(44.0 + l.pct * 0.32, 1.0), "°C"),
        r("load", K::Load, "GPU core", round(l.pct, 1.0), "%"),
        r("power", K::Power, "Board power", round(l.board_w, 0.1), "W"),
        r("power_limit", K::Power, "Power limit", 600.0, "W"),
        r(
            "clock_graphics",
            K::Clock,
            "Core",
            round(2010.0 + l.pct * 5.2, 15.0),
            "MHz",
        ),
        r("clock_memory", K::Clock, "Memory", 14001.0, "MHz"),
        r("fan1", K::Load, "Fan 1 speed", fan_pct, "%"),
        r("fan2", K::Load, "Fan 2 speed", fan_pct, "%"),
        r(
            "fan1_rpm",
            K::Fan,
            "Fan 1",
            round(fan_pct * 36.0, 10.0),
            "RPM",
        ),
        r(
            "fan2_rpm",
            K::Fan,
            "Fan 2",
            round(fan_pct * 40.0, 10.0),
            "RPM",
        ),
        r(
            "vram_used",
            K::Data,
            "VRAM used",
            round(2.1 + l.pct * 0.12, 0.01),
            "GB",
        ),
    ]
}

/// Each pin's share of a current: the middle pins a little busier.
fn pin_share(n: usize) -> f64 {
    1.0 + (n as f64 - 3.5).abs().mul_add(-0.02, 0.025)
}

/// ASUS Power Detector+: the connector's pins, a little below the cable.
fn power_detector(l: &Load) -> Vec<SensorReading> {
    let hw = "ROG Astral RTX 5090 OC";
    let r = |id: &str, kind, label: &str, value, unit| {
        reading(
            format!("asus_power/{CARD}/{id}"),
            hw,
            kind,
            label,
            value,
            unit,
        )
    };
    let volts = 12.04;
    let watts = l.cable_w - 2.0 - l.cable_w * 0.004;
    let amps = watts / volts;
    let mut out = Vec::new();
    let mut max: f64 = 0.0;
    for n in 1..=PINS {
        let a = round(amps / PINS as f64 * pin_share(n), 0.01);
        max = max.max(a);
        out.push(r(
            &format!("pin{n}_current"),
            K::Current,
            &format!("Pin {n} current"),
            a,
            "A",
        ));
        out.push(r(
            &format!("pin{n}_voltage"),
            K::Voltage,
            &format!("Pin {n} voltage"),
            volts,
            "V",
        ));
        out.push(r(
            &format!("pin{n}_power"),
            K::Power,
            &format!("Pin {n} power"),
            round(a * volts, 0.1),
            "W",
        ));
    }
    let avg = amps / PINS as f64;
    out.extend([
        r("power", K::Power, "Connector power", round(watts, 0.1), "W"),
        r(
            "current",
            K::Current,
            "Connector current",
            round(amps, 0.1),
            "A",
        ),
        r("current_max", K::Current, "Highest pin current", max, "A"),
        r(
            "imbalance",
            K::Load,
            "Busiest pin above the average",
            round((max / avg - 1.0) * 100.0, 0.1),
            "%",
        ),
        r("pins_idle", K::Other, "Pins without current", 0.0, ""),
        r("input_voltage", K::Voltage, "Input voltage", volts, "V"),
    ]);
    out
}

/// The WireView on the card's cable.
fn wireview(l: &Load) -> Vec<SensorReading> {
    let hw = "WireView Pro II";
    let r = |id: &str, kind, label: &str, value, unit| {
        reading(
            format!("wireview/{SERIAL}/{id}"),
            hw,
            kind,
            label,
            value,
            unit,
        )
    };
    let volts = 12.08;
    let amps = l.cable_w / volts;
    let mut out = Vec::new();
    for n in 1..=PINS {
        let a = round(amps / PINS as f64 * pin_share(n), 0.01);
        out.push(r(
            &format!("pin{n}_voltage"),
            K::Voltage,
            &format!("12V pin {n} voltage"),
            volts,
            "V",
        ));
        out.push(r(
            &format!("pin{n}_current"),
            K::Current,
            &format!("12V pin {n} current"),
            a,
            "A",
        ));
        out.push(r(
            &format!("pin{n}_power"),
            K::Power,
            &format!("12V pin {n} power"),
            round(a * volts, 0.1),
            "W",
        ));
    }
    out.extend([
        r("power", K::Power, "Total power", round(l.cable_w, 0.1), "W"),
        r(
            "current",
            K::Current,
            "Total current",
            round(amps, 0.01),
            "A",
        ),
        r("voltage", K::Voltage, "Average voltage", volts, "V"),
        r(
            "temp_in",
            K::Temperature,
            "Onboard temperature (in)",
            round(29.0 + l.pct * 0.08, 0.1),
            "°C",
        ),
        r(
            "temp_out",
            K::Temperature,
            "Onboard temperature (out)",
            round(30.0 + l.pct * 0.1, 0.1),
            "°C",
        ),
    ]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The three measure the same card a little apart, within the margin.
    #[test]
    fn the_demo_card_reads_three_ways() {
        for t in [0.0, 30.0, 70.0, 140.0] {
            let l = Load::at(t);
            let all: Vec<SensorReading> = [driver(&l), power_detector(&l), wireview(&l)].concat();
            let get = |id: &str| all.iter().find(|r| r.id == id).map(|r| r.value).unwrap();
            let (board, connector, cable) = (
                get("nvml/pci-1-0-0/power"),
                get("asus_power/pci-1-0-0/power"),
                get("wireview/DEMO0WV2/power"),
            );
            assert!(
                board > cable && cable > connector,
                "{board} {cable} {connector}"
            );
            assert!(cable - connector < crate::sensor_parts::allowed_w(cable, connector));
            let refs: Vec<(&SensorReading, &'static str)> = all.iter().map(|r| (r, "x")).collect();
            let p = crate::sensor_parts::power(refs).unwrap();
            assert_eq!(p.headline, "wireview/DEMO0WV2/power");
            assert!(!p.too_far);
        }
    }
}

//! What the GPU page shows from the sensor thread next to a card: ASUS Power
//! Detector+, the 12V-2x6 pin currents of ROG Astral cards with ASUS's level for
//! each, and GPU Tweak III's thermal map (`power_detector` in `GET /api/gpu`).
//! The sensor thread reads the chip once a second while experimental drivers are
//! on (`candela_sensors`' `asus_power` source); this only looks its readings up by
//! the card's PCI address, so the GPU page never touches the card's I²C port
//! itself.

use crate::state::{AppState, SensorTable, lock};
use candela_gpu::GpuView;
use candela_smbus::asus_power::{self, PINS, PinLevel};
use candela_smbus::pci::{PciAddress, PciIds};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// Readings not seen for this many sensor rounds (seconds) aren't shown.
const FRESH_ROUNDS: u32 = 3;
/// The sensor source's name (`AsusPowerSource`).
const SOURCE: &str = "ASUS Power Detector+";

/// The currents of a power plug's six 12 V pins, A.
pub type PinAmps = [f64; PINS];
/// What each pin is rated for, and the current no pin may reach even for a moment.
pub const PIN_RATING_A: f64 = asus_power::PIN_RATING_A;
pub const PIN_ALERT_A: f64 = asus_power::PIN_ALERT_A;

/// The pins (1 to 6) without current while the others carry much.
pub fn idle_pins(amps: &PinAmps) -> Vec<usize> {
    asus_power::idle_of(amps)
}

/// A power plug whose pins Candela reads: the ids of their sensors.
#[derive(Clone, Debug, PartialEq)]
pub struct Plug {
    ids: [String; PINS],
    /// The plug of the card asked for: its own Power Detector+, or a WireView
    /// the Monitor page has with this card.
    pub of_card: bool,
}

/// The plugs that matter to the card at PCI address `pci` (bus, device,
/// function): its own Power Detector+ and every WireView, but one on another
/// card's cable.
pub fn plugs(s: &AppState, pci: Option<(u8, u8, u8)>) -> Vec<Plug> {
    let mut out = Vec::new();
    if let Some((bus, device, function)) = pci {
        let key = asus_power::pci_key(PciAddress { bus, device, function });
        out.push(Plug { ids: std::array::from_fn(|i| format!("asus_power/{key}/pin{}_current", i + 1)), of_card: true });
    }
    let mine = pci.map(|(b, d, f)| format!("gpu:pci-{b}-{d}-{f}"));
    let first: Vec<String> = lock(&s.sensors).entries.keys().filter(|id| wireview_pins(id).is_some()).cloned().collect();
    if first.is_empty() {
        return out;
    }
    let view = crate::sensor_parts::View::now(s);
    for id in first {
        let part = view.parts.of(&id).map(|(p, _)| p.key.clone());
        let of_card = part.is_some() && part == mine;
        if !of_card && part.is_some_and(|p| p.starts_with("gpu:")) {
            continue;
        }
        if let Some(ids) = wireview_pins(&id) {
            out.push(Plug { ids, of_card });
        }
    }
    out
}

/// The six pins' sensors of the WireView whose first pin is sensor `id`: its
/// serial source's, or wireviewd's hwmon chip's on Linux.
fn wireview_pins(id: &str) -> Option<[String; PINS]> {
    let (group, first) = id.rsplit_once('/')?;
    match first {
        "pin1_current" if group.starts_with("wireview/") => Some(std::array::from_fn(|i| format!("{group}/pin{}_current", i + 1))),
        "curr1" if group.starts_with("hwmon/wireview") => Some(std::array::from_fn(|i| format!("{group}/curr{}", i + 1))),
        _ => None,
    }
}

/// The plug's currents now; `None` while one of the six isn't fresh.
pub fn pin_amps(s: &AppState, plug: &Plug) -> Option<PinAmps> {
    let table = lock(&s.sensors);
    let mut out = [0.0; PINS];
    for (a, id) in out.iter_mut().zip(&plug.ids) {
        *a = table.entries.get(id).filter(|(_, age)| *age < FRESH_ROUNDS).map(|(e, _)| e.reading.value)?;
    }
    Some(out)
}

/// The GPU views as JSON, each with `power_detector` where the card has one,
/// and where it sits: its part key on the Monitor page (`part`), its slot where
/// the system names it (`slot`) and that or its address (`place`). A card the
/// user named has that `name` (the driver's in `auto_name`); the cards come in
/// the user's order (`sensor_parts::GraphicsCards`).
pub fn with_sensors(s: &AppState, views: Vec<GpuView>, experimental: bool) -> Value {
    let (placed, cards, demo) = {
        let c = lock(&s.config);
        (c.gpu_board_sensors.clone(), c.graphics_cards.clone(), s.overrides.demo(&c))
    };
    let table = lock(&s.sensors);
    let mut out: Vec<(usize, Value)> = views
        .into_iter()
        .map(|v| {
            let pd = power_detector(&v, &table, experimental, &placed);
            let mut out = serde_json::to_value(&v).unwrap_or(Value::Null);
            let mut first = usize::MAX;
            if let Some(obj) = out.as_object_mut() {
                if let Some(pd) = pd {
                    obj.insert("power_detector".into(), pd);
                }
                if let Some(pci) = v.pci {
                    let key = format!("gpu:pci-{}-{}-{}", pci.bus, pci.device, pci.function);
                    let place = crate::gpu_slots::place(pci.bus, pci.device, pci.function, demo);
                    let part = crate::sensor_parts::Part {
                        pci: Some(place.address),
                        slot: place.slot.clone(),
                        ..Default::default()
                    };
                    obj.insert("part".into(), json!(key));
                    obj.insert("place".into(), json!(part.place()));
                    if let Some(slot) = place.slot {
                        obj.insert("slot".into(), json!(slot));
                    }
                    if let Some(mine) = cards.name_of(&key, &v.name) {
                        obj.insert("auto_name".into(), json!(v.name));
                        obj.insert("name".into(), json!(mine));
                    }
                    first = cards.order.iter().position(|k| *k == key).unwrap_or(usize::MAX);
                }
            }
            (first, out)
        })
        .collect();
    // The user's first card first; the others as the drivers list them.
    out.sort_by_key(|(first, _)| *first);
    Value::Array(out.into_iter().map(|(_, v)| v).collect())
}

/// The owner's placings of the board temperatures, by card model (`1043:89E3`):
/// word (`w0`) → sensor on the board (`SU317`).
pub type Placings = BTreeMap<String, BTreeMap<String, String>>;

/// A card model's key in [`Placings`]: its PCI subsystem ids, `1043:89E3`.
pub fn model_key(subsystem_device: u16) -> String {
    format!("{:04X}:{subsystem_device:04X}", asus_power::ASUS)
}

/// The card's Power Detector+, if it has one: its readings, or why there are none.
/// The demo's Astral reads made-up values, so its page can be tried.
fn power_detector(v: &GpuView, table: &SensorTable, experimental: bool, placed: &Placings) -> Option<Value> {
    let pci = v.pci?;
    let card = asus_power::find_card(&PciIds {
        vendor: pci.vendor,
        device: pci.device_id,
        subsystem_vendor: pci.subsystem_vendor,
        subsystem_device: pci.subsystem_device,
    })?;
    let key = asus_power::pci_key(PciAddress {
        bus: pci.bus,
        device: pci.device,
        function: pci.function,
    });
    let mut out = Map::new();
    out.insert("card".into(), json!(card.name));
    out.insert("confirmed".into(), json!(card.confirmed));
    // ASUS's levels per pin, as GPU Tweak III has them.
    out.insert(
        "levels".into(),
        json!({
            "low_a": asus_power::PIN_LOW_A,
            "warn_a": asus_power::PIN_WARN_A,
            "alert_a": asus_power::PIN_ALERT_A,
            "critical_a": asus_power::PIN_CRITICAL_A,
        }),
    );
    out.insert("rating_a".into(), json!(asus_power::PIN_RATING_A));
    let demo = (v.backend == "demo").then(|| demo_table(&key, v));
    let table = demo.as_ref().unwrap_or(table);
    let (state, message) = if !experimental && demo.is_none() {
        (
            "off",
            Some("Candela reads Power Detector+ with experimental drivers on: it reads the chip the way GPU Tweak III does, but hasn't been tried on a card yet.".to_string()),
        )
    } else if let Some(mut readings) = readings(&key, table, v) {
        if let Some(Value::Object(board)) = readings.get_mut("board") {
            board_places(board, pci.subsystem_device, placed);
        }
        out.extend(readings);
        ("ok", None)
    } else {
        match table.sources.iter().find(|x| x.name == SOURCE) {
            Some(src) if !src.ok => ("error", src.error.clone()),
            _ => (
                "waiting",
                Some("Waiting for the first reading.".to_string()),
            ),
        }
    };
    out.insert("state".into(), json!(state));
    if let Some(m) = message {
        out.insert("message".into(), json!(m));
    }
    Some(Value::Object(out))
}

/// What the board temperatures add where Candela knows the card's board: the
/// card model, the board's sensor chips with where they are, the two words each may be
/// and the one shown there (`word`, the owner's placing applied), and where the owner
/// found each word (`placed`, `w0` → `SU317`).
fn board_places(board: &mut Map<String, Value>, subsystem: u16, placed: &Placings) {
    let model = model_key(subsystem);
    board.insert("model".into(), json!(model));
    let Some(layout) = asus_power::board_layout(subsystem) else {
        return;
    };
    // Only what still fits the board (a stored placing outlives a change of it).
    let mine: Vec<(&str, &str)> = placed
        .get(&model)
        .into_iter()
        .flatten()
        .map(|(w, s)| (w.as_str(), s.as_str()))
        .filter(|at| asus_power::check_placing(layout, [*at]).is_ok())
        .collect();
    let spots: Vec<Value> = layout
        .spots
        .iter()
        .zip(asus_power::shown_words(layout, mine.iter().copied()))
        .map(|(s, word)| {
            json!({
                "name": s.name,
                "x": f64::from(s.x) / 1000.0,
                "y": f64::from(s.y) / 1000.0,
                "place": s.place,
                "words": s.words,
                "word": word,
            })
        })
        .collect();
    board.insert("layout".into(), json!({ "id": layout.id, "name": layout.name, "spots": spots }));
    let mine = mine.into_iter().map(|(w, s)| (w.to_string(), json!(s))).collect();
    board.insert("placed".into(), Value::Object(mine));
}

/// Writes the eight board temperatures of the card at this PCI address into the log, on
/// one line ("Board sensors after 'Full power' (30 s): w0 52.1 …"), for a card that has
/// them. Which chip on the board each word is isn't known: the loads of the tests warm
/// the board's parts one after the other, and these lines show which word follows. The
/// words are up to five seconds old, as often as the chip is asked for them. `when` is
/// in Candela's own words: problem reports show the line.
pub fn log_board_sensors(s: &AppState, bus: u8, device: u8, function: u8, when: &str) {
    let key = asus_power::pci_key(PciAddress { bus, device, function });
    if let Some(words) = board_line(&key, &lock(&s.sensors)) {
        tracing::info!("Board sensors {when}: {words}");
    }
}

/// `w0 52.1 w1 49.0 …`, `-` for a word without a value; `None` for a card without them.
fn board_line(key: &str, table: &SensorTable) -> Option<String> {
    let words: Vec<Option<f64>> = (0..asus_power::BOARD_TEMPS)
        .map(|i| {
            let (e, age) = table.entries.get(&format!("asus_power/{key}/board_w{i}"))?;
            (*age < FRESH_ROUNDS).then_some(e.reading.value)
        })
        .collect();
    words.iter().any(Option::is_some).then(|| {
        let one = |(i, w): (usize, &Option<f64>)| w.map_or(format!("w{i} -"), |c| format!("w{i} {c:.1}"));
        words.iter().enumerate().map(one).collect::<Vec<_>>().join(" ")
    })
}

/// The demo Astral's voltage at its plug, V.
const DEMO_VOLTS: f64 = 12.05;

/// The currents of the demo Astral's pins at a board power, A: nearly all of it
/// comes through the plug, shared almost evenly.
pub fn demo_pins(watts: f64) -> PinAmps {
    std::array::from_fn(|i| watts * 0.95 / DEMO_VOLTS / PINS as f64 * (1.0 + (i as f64 - 2.5) * 0.02))
}

/// Made-up Power Detector+ readings for the demo's Astral: the pins share the
/// card's power, and the board's words follow its temperature, each a little
/// apart, so the map and the sensor finder can be tried.
fn demo_table(key: &str, v: &GpuView) -> SensorTable {
    use crate::state::SensorEntry;
    use candela_core::{SensorKind as K, SensorReading};
    let mut t = SensorTable::default();
    let mut add = |id: &str, kind, value: f64| {
        let r = SensorReading::new(format!("asus_power/{key}/{id}"), "Demo", kind, id, value);
        t.entries.insert(r.id.clone(), (SensorEntry::new(r), 0));
    };
    let watts = v.live.power_w.unwrap_or(120.0);
    let gpu_c = v.live.temp_c.unwrap_or(40.0);
    let volts = DEMO_VOLTS;
    let amps = watts * 0.95 / volts;
    for (n, pin) in (1..).zip(demo_pins(watts)) {
        add(&format!("pin{n}_current"), K::Current, (pin * 100.0).round() / 100.0);
        add(&format!("pin{n}_voltage"), K::Voltage, volts);
        add(&format!("pin{n}_power"), K::Power, (pin * volts * 10.0).round() / 10.0);
    }
    add("power", K::Power, (watts * 0.95).round());
    add("current", K::Current, (amps * 10.0).round() / 10.0);
    add("current_max", K::Current, (amps / PINS as f64 * 1.05 * 100.0).round() / 100.0);
    add("imbalance", K::Load, 5.0);
    add("input_voltage", K::Voltage, volts);
    add("total_power", K::Power, watts.round());
    // The owner's idle words less the GPU's 40 °C then, on top of the GPU's
    // temperature now.
    const ABOVE: [f64; 8] = [0.3, 2.9, 2.1, 2.9, 3.9, 2.6, -3.9, 1.4];
    let words: [Option<f64>; 8] = ABOVE.map(|d| Some(((gpu_c + d) * 10.0).round() / 10.0));
    for (i, c) in words.iter().enumerate() {
        add(&format!("board_w{i}"), K::Temperature, c.unwrap_or_default());
    }
    let map = asus_power::thermal_map(&words);
    for (id, c) in [
        ("thermal_top", map.top),
        ("thermal_left", map.left),
        ("thermal_right", map.right),
        ("thermal_bottom", map.bottom),
    ] {
        add(id, K::Temperature, c.unwrap_or_default());
    }
    t
}

/// The fresh readings of the card with this key, or `None` without a full frame.
fn readings(key: &str, table: &SensorTable, v: &GpuView) -> Option<Map<String, Value>> {
    let entry = |id: &str| {
        table
            .entries
            .get(&format!("asus_power/{key}/{id}"))
            .filter(|(_, age)| *age < FRESH_ROUNDS)
            .map(|(e, _)| e)
    };
    let value = |id: &str| entry(id).map(|e| e.reading.value);
    let mut pins = Vec::with_capacity(PINS);
    let mut worst = PinLevel::Normal;
    for n in 1..=PINS {
        let amps = entry(&format!("pin{n}_current"))?;
        let level = PinLevel::of(amps.reading.value);
        worst = worst.max(level);
        pins.push(json!({
            "pin": n,
            "amps": amps.reading.value,
            // The highest since Candela started reading it.
            "max_amps": amps.max,
            "volts": value(&format!("pin{n}_voltage"))?,
            "watts": value(&format!("pin{n}_power"))?,
            "level": level.as_str(),
        }));
    }
    let mut out = Map::new();
    out.insert("pins".into(), Value::Array(pins));
    out.insert("level".into(), json!(worst.as_str()));
    for (field, id) in [
        ("watts", "power"),
        ("amps", "current"),
        ("max_amps", "current_max"),
        ("imbalance_pct", "imbalance"),
        ("input_v", "input_voltage"),
        ("total_w", "total_power"),
    ] {
        out.insert(field.into(), json!(value(id)));
    }
    // The eight board temperatures by name, with their raw words (0.1 °C) to
    // compare with other tools; the names wait for an owner's confirmation.
    let words: Vec<Value> = asus_power::BOARD_WORDS
        .iter()
        .enumerate()
        .filter_map(|(i, w)| {
            let c = value(&format!("board_w{i}"))?;
            Some(json!({
                "word": i,
                "id": w.id,
                "name": w.name,
                "part": w.part.as_str(),
                "side": w.side,
                "c": c,
                "raw": format!("{:#06x}", (c * 10.0).round() as u16),
            }))
        })
        .collect();
    if !words.is_empty() {
        out.insert("board".into(), json!({ "confirmed": asus_power::BOARD_NAMES_CONFIRMED, "words": words }));
    }
    // GPU Tweak III's thermal map: four spots on the board around the GPU's own
    // temperature, with the fastest fan next to it.
    let map: Vec<(&str, Option<f64>)> = ["top", "left", "right", "bottom"]
        .into_iter()
        .map(|side| (side, value(&format!("thermal_{side}"))))
        .collect();
    if map.iter().any(|(_, t)| t.is_some()) {
        let mut m: Map<String, Value> =
            map.into_iter().map(|(k, t)| (k.into(), json!(t))).collect();
        m.insert("centre".into(), json!(v.live.temp_c));
        let fastest = v
            .live
            .fans
            .iter()
            .filter_map(|f| f.rpm)
            .fold(None, |m: Option<f64>, r| Some(m.map_or(r, |m| m.max(r))));
        m.insert("fan_rpm".into(), json!(fastest.or(v.live.fan_rpm)));
        out.insert("thermal_map".into(), Value::Object(m));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{SensorEntry, SourceStatus};
    use candela_core::{SensorKind, SensorReading};
    use candela_gpu::fake::FakeGpu;
    use candela_gpu::{Context, Pci};

    fn astral() -> GpuView {
        let mut gpu = FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090");
        gpu.pci = Some(Pci {
            bus: 1,
            device: 0,
            function: 0,
            vendor: 0x10DE,
            device_id: 0x2B85,
            subsystem_vendor: 0x1043,
            subsystem_device: 0x89E3,
        });
        candela_gpu::tuning::view(
            &gpu.reading(),
            Context::default(),
            &Default::default(),
            None,
        )
    }

    fn table(age: u32) -> SensorTable {
        let mut t = SensorTable::default();
        let mut add = |id: String, kind, value: f64| {
            let r = SensorReading::new(
                format!("asus_power/pci-1-0-0/{id}"),
                "Astral",
                kind,
                "x",
                value,
            );
            t.entries.insert(r.id.clone(), (SensorEntry::new(r), age));
        };
        for n in 1..=6 {
            add(
                format!("pin{n}_current"),
                SensorKind::Current,
                8.0 + f64::from(n) / 10.0,
            );
            add(format!("pin{n}_voltage"), SensorKind::Voltage, 11.9);
            add(format!("pin{n}_power"), SensorKind::Power, 96.0);
        }
        add("power".into(), SensorKind::Power, 576.0);
        add("current".into(), SensorKind::Current, 50.1);
        add("current_max".into(), SensorKind::Current, 8.6);
        add("imbalance".into(), SensorKind::Load, 3.0);
        add("input_voltage".into(), SensorKind::Voltage, 11.9);
        add("total_power".into(), SensorKind::Power, 583.0);
        add("thermal_top".into(), SensorKind::Temperature, 40.2);
        add("thermal_bottom".into(), SensorKind::Temperature, 41.0);
        add("board_w0".into(), SensorKind::Temperature, 40.5);
        add("board_w6".into(), SensorKind::Temperature, 36.3);
        t
    }

    #[test]
    fn readings_of_the_card_by_pci_address() {
        let pd = power_detector(&astral(), &table(0), true, &Placings::new()).unwrap();
        assert_eq!(pd["state"], "ok");
        assert_eq!(pd["card"], "ROG Astral RTX 5090 OC");
        assert_eq!(pd["levels"]["warn_a"], 9.2);
        assert_eq!(pd["levels"]["critical_a"], 17.0);
        assert_eq!(pd["pins"][5]["pin"], 6);
        assert_eq!(pd["pins"][5]["amps"], 8.6);
        assert_eq!(pd["pins"][5]["level"], "normal");
        assert_eq!(pd["pins"][0]["volts"], 11.9);
        assert_eq!(pd["level"], "normal");
        assert_eq!(pd["max_amps"], 8.6);
        assert_eq!(pd["input_v"], 11.9);
        assert_eq!(pd["total_w"], 583.0);
        let map = &pd["thermal_map"];
        assert_eq!(
            (map["top"].clone(), map["right"].clone()),
            (json!(40.2), Value::Null)
        );
        // Its centre is the GPU's own temperature; the fan, the fastest one.
        assert_eq!(map["centre"], json!(astral().live.temp_c));
        assert_eq!(map["fan_rpm"], 1240.0);
        // Every word that reads, by name, with its raw word.
        let board = &pd["board"];
        assert_eq!(board["confirmed"], false);
        assert_eq!(board["words"].as_array().unwrap().len(), 2);
        assert_eq!(
            board["words"][0],
            json!({"word": 0, "id": "w0", "name": "Left VRM", "part": "vrm", "side": "left", "c": 40.5, "raw": "0x0195"})
        );
        assert_eq!(board["words"][1]["side"], Value::Null, "w6: not on GPU Tweak III's map");
        assert_eq!(board["words"][1]["raw"], "0x016b");
        // The board's sensor chips, and no placing yet.
        assert_eq!(board["model"], "1043:89E3");
        assert_eq!(board["layout"]["id"], "astral-5090");
        assert_eq!(board["placed"], json!({}));
        // An owner's placing, without what no longer fits the board.
        let mut placed = Placings::new();
        placed.insert(
            "1043:89E3".into(),
            [("w0", "SU310"), ("w9", "SU317"), ("w4", "SU399")]
                .into_iter()
                .map(|(w, s)| (w.to_string(), s.to_string()))
                .collect(),
        );
        let pd = power_detector(&astral(), &table(0), true, &placed).unwrap();
        assert_eq!(pd["board"]["placed"], json!({"w0": "SU310"}));
    }

    #[test]
    fn each_chip_shows_one_word_and_an_owners_placing_moves_it() {
        let words = |placed: &Placings| -> BTreeMap<String, u64> {
            let pd = power_detector(&astral(), &table(0), true, placed).unwrap();
            let spots = pd["board"]["layout"]["spots"].as_array().unwrap().clone();
            assert!(spots.iter().all(|s| s["words"].as_array().unwrap().len() == 2), "the pair stays");
            spots.iter().map(|s| (s["name"].as_str().unwrap().to_string(), s["word"].as_u64().unwrap())).collect()
        };
        let shown = words(&Placings::new());
        let of = |m: &BTreeMap<String, u64>, chips: [&str; 4]| chips.map(|c| m[c]);
        assert_eq!(of(&shown, ["SU310", "SU317", "SU313", "SU314"]), [0, 7, 2, 5]);
        assert_eq!(of(&shown, ["SU315", "SU316", "SU311", "SU312"]), [1, 3, 6, 4]);
        // The owner found w4 at SU311; a placing that doesn't fit the board counts for nothing.
        let placed = [("w4", "SU311"), ("w0", "SU999")].map(|(w, s)| (w.to_string(), s.to_string()));
        let shown = words(&Placings::from([("1043:89E3".into(), placed.into())]));
        assert_eq!(of(&shown, ["SU311", "SU312", "SU310", "SU317"]), [4, 6, 0, 7]);
    }

    #[test]
    fn the_board_sensors_go_into_the_log_on_one_line() {
        assert_eq!(board_line("pci-1-0-0", &table(0)).unwrap(), "w0 40.5 w1 - w2 - w3 - w4 - w5 - w6 36.3 w7 -");
        assert_eq!(board_line("pci-1-0-0", &table(FRESH_ROUNDS)), None, "old");
        assert_eq!(board_line("pci-2-0-0", &table(0)), None, "a card without them");
    }

    #[test]
    fn the_demo_astral_reads_made_up_values() {
        let mut gpu = FakeGpu::nvidia("demo:gpu0", "Demo NVIDIA GPU");
        gpu.backend = "demo";
        gpu.pci = Some(Pci {
            bus: 1,
            device: 0,
            function: 0,
            vendor: 0x10DE,
            device_id: 0x2B85,
            subsystem_vendor: 0x1043,
            subsystem_device: 0x89E3,
        });
        let v = candela_gpu::tuning::view(&gpu.reading(), Context::default(), &Default::default(), None);
        // Without experimental drivers too: it touches no card.
        let pd = power_detector(&v, &SensorTable::default(), false, &Placings::new()).unwrap();
        assert_eq!(pd["state"], "ok");
        assert_eq!(pd["pins"].as_array().unwrap().len(), PINS);
        let words = pd["board"]["words"].as_array().unwrap();
        assert_eq!(words.len(), 8);
        let gpu_c = v.live.temp_c.unwrap();
        assert!(words.iter().all(|w| (w["c"].as_f64().unwrap() - gpu_c).abs() < 5.0));
        assert_eq!(pd["board"]["layout"]["spots"].as_array().unwrap().len(), 8);
    }

    #[test]
    fn a_pin_past_asus_levels() {
        let mut t = table(0);
        let r = SensorReading::new(
            "asus_power/pci-1-0-0/pin3_current",
            "Astral",
            SensorKind::Current,
            "x",
            12.7,
        );
        t.entries.insert(r.id.clone(), (SensorEntry::new(r), 0));
        let r = SensorReading::new(
            "asus_power/pci-1-0-0/pin4_current",
            "Astral",
            SensorKind::Current,
            "x",
            0.0,
        );
        t.entries.insert(r.id.clone(), (SensorEntry::new(r), 0));
        let pd = power_detector(&astral(), &t, true, &Placings::new()).unwrap();
        assert_eq!(pd["pins"][2]["level"], "alert");
        // A pin that carries nothing is a bad contact: ASUS warns.
        assert_eq!(pd["pins"][3]["level"], "warning");
        assert_eq!(pd["level"], "alert");
    }

    #[test]
    fn why_there_are_no_readings() {
        let pd = power_detector(&astral(), &table(0), false, &Placings::new()).unwrap();
        assert_eq!(pd["state"], "off");
        assert!(pd.get("pins").is_none());
        // Stale readings are not shown.
        let pd = power_detector(&astral(), &table(FRESH_ROUNDS), true, &Placings::new()).unwrap();
        assert_eq!(pd["state"], "waiting");
        let mut t = SensorTable::default();
        t.sources.push(SourceStatus {
            name: SOURCE.into(),
            ok: false,
            error: Some("ROG Astral RTX 5090 OC: no permission to open /dev/i2c-4".into()),
            readings: 0,
        });
        let pd = power_detector(&astral(), &t, true, &Placings::new()).unwrap();
        assert_eq!(pd["state"], "error");
        assert!(pd["message"].as_str().unwrap().contains("/dev/i2c-4"));
    }

    #[test]
    fn other_cards_have_none() {
        let plain = candela_gpu::tuning::view(
            &FakeGpu::nvidia("nvml:GPU-2", "NVIDIA GeForce RTX 3090").reading(),
            Context::default(),
            &Default::default(),
            None,
        );
        assert!(power_detector(&plain, &table(0), true, &Placings::new()).is_none());
    }
}

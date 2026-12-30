//! The part rules, the user's choices, a card's power sources and update rates.

use super::*;
use candela_core::SensorKind as K;

fn r(id: &str, hardware: &str, kind: K, label: &str, value: f64) -> SensorReading {
    SensorReading::new(id, hardware, kind, label, value)
}

fn dev(id: &str, name: &str, kind: DeviceKind) -> DeviceFacts {
    DeviceFacts {
        id: id.into(),
        name: name.into(),
        kind,
    }
}

/// A PC like the demo's: a processor, the system's memory, an ROG Astral RTX
/// 5090 read by NVML, ASUS Power Detector+ and a WireView, a second card, an AIO
/// read by Candela and through hwmon, lighting with update rates.
fn pc() -> (Vec<SensorReading>, Vec<DeviceFacts>) {
    let readings = vec![
        r(
            "system/cpu/load",
            "AMD Ryzen 9 7950X3D",
            K::Load,
            "CPU total",
            10.0,
        ),
        r(
            "system/cpu/clock",
            "AMD Ryzen 9 7950X3D",
            K::Clock,
            "Average core clock",
            4200.0,
        ),
        r(
            "hwmon/k10temp-pci-00c3/temp1",
            "AMD Ryzen 9 7950X3D",
            K::Temperature,
            "Tctl",
            55.0,
        ),
        r(
            "system/mem/load",
            "System memory",
            K::Load,
            "Physical memory load",
            30.0,
        ),
        r(
            "system/mem/used",
            "System memory",
            K::Data,
            "Physical memory used",
            9.5,
        ),
        r(
            "hwmon/spd5118-i2c-1-51/temp1",
            "DDR5 DIMM 2",
            K::Temperature,
            "Temperature",
            41.0,
        ),
        r(
            "nvml/pci-1-0-0/temp",
            "NVIDIA GeForce RTX 5090",
            K::Temperature,
            "GPU core",
            60.0,
        ),
        r(
            "nvml/pci-1-0-0/load",
            "NVIDIA GeForce RTX 5090",
            K::Load,
            "GPU core",
            90.0,
        ),
        r(
            "nvml/pci-1-0-0/power",
            "NVIDIA GeForce RTX 5090",
            K::Power,
            "Board power",
            430.0,
        ),
        r(
            "nvml/pci-1-0-0/power_limit",
            "NVIDIA GeForce RTX 5090",
            K::Power,
            "Power limit",
            600.0,
        ),
        r(
            "asus_power/pci-1-0-0/power",
            "ROG Astral RTX 5090 OC",
            K::Power,
            "Connector power",
            409.0,
        ),
        r(
            "asus_power/pci-1-0-0/pin1_current",
            "ROG Astral RTX 5090 OC",
            K::Current,
            "Pin 1 current",
            5.7,
        ),
        r(
            "wireview/DEMO1/power",
            "WireView Pro II",
            K::Power,
            "Total power",
            412.0,
        ),
        r(
            "wireview/DEMO1/pin1_current",
            "WireView Pro II",
            K::Current,
            "Pin 1",
            5.7,
        ),
        r(
            "nvml/pci-2-0-0/temp",
            "NVIDIA GeForce RTX 3090",
            K::Temperature,
            "GPU core",
            47.0,
        ),
        r(
            "hwmon/kraken3-hid-3-1/temp1",
            "NZXT Kraken Elite",
            K::Temperature,
            "Coolant",
            31.0,
        ),
        r(
            "hid:kraken/liquid",
            "NZXT Kraken Elite",
            K::Temperature,
            "Liquid temperature",
            31.2,
        ),
        r(
            "hid:kraken/pump",
            "NZXT Kraken Elite",
            K::Fan,
            "Pump",
            2600.0,
        ),
        r(
            "hwmon/nct6799-isa-0290/fan2",
            "Motherboard (NCT6799D)",
            K::Fan,
            "CPU fan",
            900.0,
        ),
        r(
            "candela/virtual:gpu/update_rate",
            "ROG Astral GeForce RTX 5090 OC",
            K::Other,
            "Update rate",
            60.0,
        ),
        r(
            "candela/virtual:ram/update_rate",
            "Dominator Titanium DDR5",
            K::Other,
            "Update rate",
            60.0,
        ),
        r(
            "candela/virtual:board/update_rate",
            "ROG Crosshair X870E Extreme",
            K::Other,
            "Update rate",
            60.0,
        ),
        r(
            "candela/virtual:mouse/update_rate",
            "ROG Harpe II",
            K::Other,
            "Update rate",
            60.0,
        ),
        r(
            "calc/delta",
            "Calculated",
            K::Temperature,
            "Loop delta",
            6.0,
        ),
    ];
    let devices = vec![
        dev(
            "virtual:gpu",
            "ROG Astral GeForce RTX 5090 OC",
            DeviceKind::Gpu,
        ),
        dev("virtual:ram", "Dominator Titanium DDR5", DeviceKind::Memory),
        dev(
            "virtual:board",
            "ROG Crosshair X870E Extreme",
            DeviceKind::Motherboard,
        ),
        dev("virtual:mouse", "ROG Harpe II", DeviceKind::Mouse),
        dev("hid:kraken", "NZXT Kraken Elite", DeviceKind::Cooler),
    ];
    (readings, devices)
}

fn find(
    readings: &[SensorReading],
    devices: &[DeviceFacts],
    chosen: &BTreeMap<String, String>,
) -> Parts {
    let refs: Vec<&SensorReading> = readings.iter().collect();
    Parts::find(&refs, devices, chosen, &GraphicsCards::default())
}

fn part_of<'a>(parts: &'a Parts, id: &str) -> &'a str {
    parts.of(id).map(|(p, _)| p.key.as_str()).unwrap_or("none")
}

#[test]
fn group_keys() {
    let devices = [dev("hid:kraken", "Kraken", DeviceKind::Cooler)];
    let g = |id: &str| group_key(id, &devices);
    assert_eq!(g("nvml/pci-1-0-0/temp"), "nvml/pci-1-0-0");
    assert_eq!(g("hwmon/k10temp-pci-00c3/temp1"), "hwmon/k10temp-pci-00c3");
    assert_eq!(g("system/cpu/0/load"), "system/cpu");
    assert_eq!(g("lhm/gpu-nvidia/0/temperature/2"), "lhm/gpu-nvidia/0");
    assert_eq!(g("hid:kraken/liquid"), "hid:kraken");
    assert_eq!(g("candela/virtual:gpu/update_rate"), "candela/virtual:gpu");
    assert_eq!(g("calc/x"), "calc");
    assert_eq!(g("something/else/x"), "something/else");
}

#[test]
fn pci_places_and_models() {
    assert_eq!(
        gpu_key_of_decimal("pci-0-27-0").as_deref(),
        Some("gpu:pci-0-27-0")
    );
    assert_eq!(
        gpu_key_of_hwmon("pci-0300").as_deref(),
        Some("gpu:pci-3-0-0")
    );
    assert_eq!(
        gpu_key_of_hwmon("pci-00c3").as_deref(),
        Some("gpu:pci-0-24-3")
    );
    assert_eq!(
        gpu_key_of_device("asus_ene_gpu:pci-01:00.0").as_deref(),
        Some("gpu:pci-1-0-0")
    );
    assert_eq!(
        gpu_key_of_device("asus_ene_gpu:pci-1b:00.0, address 0x67").as_deref(),
        Some("gpu:pci-27-0-0")
    );
    assert_eq!(
        gpu_model("ROG Astral GeForce RTX 5090 OC").as_deref(),
        Some("rtx 5090")
    );
    assert_eq!(
        gpu_model("NVIDIA GeForce RTX 4070 Ti SUPER").as_deref(),
        Some("rtx 4070 ti super")
    );
    assert_eq!(
        gpu_model("AMD Radeon RX 7900 XTX").as_deref(),
        Some("rx 7900 xtx")
    );
    assert_eq!(
        gpu_model("Intel(R) Arc(TM) A770 Graphics").as_deref(),
        Some("arc a770")
    );
    assert_eq!(gpu_model("AMD Radeon(TM) Graphics"), None);
}

/// The user's choice that puts the WireView on the RTX 5090's cable: with two
/// cards nothing tells Candela which.
fn wireview_on_5090() -> BTreeMap<String, String> {
    BTreeMap::from([("wireview/DEMO1".to_string(), "gpu:pci-1-0-0".to_string())])
}

/// One part per piece of hardware, whatever reads it.
#[test]
fn sources_of_one_part_merge() {
    let (readings, devices) = pc();
    // Two cards: the WireView waits for the user (Power Detector+ on one of them
    // says nothing about which cable the WireView is on).
    let unsure = find(&readings, &devices, &BTreeMap::new());
    assert_eq!(part_of(&unsure, "wireview/DEMO1/power"), "src:wireview/DEMO1");
    let g = unsure.groups.iter().find(|g| g.key == "wireview/DEMO1").unwrap();
    assert!(g.pick);
    assert!(unsure.part("src:wireview/DEMO1").unwrap().unplaced);
    assert_eq!(g.targets, ["gpu:pci-1-0-0", "gpu:pci-2-0-0"]);
    let parts = find(&readings, &devices, &wireview_on_5090());
    let p = |id| part_of(&parts, id);
    // The processor: the system source and k10temp.
    assert_eq!(p("system/cpu/load"), "cpu");
    assert_eq!(p("hwmon/k10temp-pci-00c3/temp1"), "cpu");
    // The memory: the system's, the DIMMs' temperatures and the memory lighting.
    assert_eq!(p("system/mem/used"), "memory");
    assert_eq!(p("hwmon/spd5118-i2c-1-51/temp1"), "memory");
    assert_eq!(p("candela/virtual:ram/update_rate"), "memory");
    // The card: NVML, Power Detector+, the WireView (the user's choice) and its
    // lighting (by its model).
    for id in [
        "nvml/pci-1-0-0/temp",
        "asus_power/pci-1-0-0/power",
        "wireview/DEMO1/power",
        "candela/virtual:gpu/update_rate",
    ] {
        assert_eq!(p(id), "gpu:pci-1-0-0", "{id}");
    }
    assert_eq!(p("nvml/pci-2-0-0/temp"), "gpu:pci-2-0-0");
    // The AIO: Candela's driver and its hwmon chip.
    assert_eq!(p("hid:kraken/liquid"), "dev:hid:kraken");
    assert_eq!(p("hwmon/kraken3-hid-3-1/temp1"), "dev:hid:kraken");
    // The motherboard: its Super I/O chip and its lighting.
    assert_eq!(p("hwmon/nct6799-isa-0290/fan2"), "board");
    assert_eq!(p("candela/virtual:board/update_rate"), "board");
    // A mouse is a device of its own; calculated sensors are their own part.
    assert_eq!(p("candela/virtual:mouse/update_rate"), "dev:virtual:mouse");
    assert_eq!(p("calc/delta"), "calculated");

    let card = parts.part("gpu:pci-1-0-0").unwrap();
    assert_eq!(card.kind, PartKind::GraphicsCard);
    // Named by its lighting (the user's name for the board), then ASUS's, then the driver's.
    assert_eq!(card.name, "ROG Astral GeForce RTX 5090 OC");
    assert_eq!(
        card.sources,
        ["NVML", "Power Detector+", "WireView", "Candela"]
    );
    assert_eq!(parts.part("cpu").unwrap().name, "AMD Ryzen 9 7950X3D");
    assert_eq!(parts.part("board").unwrap().name, "Motherboard (NCT6799D)");
    assert_eq!(
        parts.part("dev:hid:kraken").unwrap().kind,
        PartKind::Cooling
    );
    // Listed by kind.
    let kinds: Vec<PartKind> = parts.parts.iter().map(|p| p.kind).collect();
    let mut sorted = kinds.clone();
    sorted.sort();
    assert_eq!(kinds, sorted);
    // Each reading says its source.
    assert_eq!(
        parts.reading_json("wireview/DEMO1/power")["source"],
        "WireView"
    );
    assert_eq!(parts.reading_json("hid:kraken/pump")["source"], "Device");
    assert_eq!(parts.reading_json("hid:kraken/pump")["group"], "hid:kraken");
}

/// The WireView goes to the only discrete card; with two and no Power Detector+
/// it is a part of its own, until the user says which.
#[test]
fn the_wireview_rule() {
    let w = r(
        "wireview/S/power",
        "WireView Pro II",
        K::Power,
        "Total power",
        300.0,
    );
    let a = r(
        "nvml/pci-1-0-0/temp",
        "NVIDIA GeForce RTX 4090",
        K::Temperature,
        "GPU core",
        50.0,
    );
    let b = r(
        "nvml/pci-2-0-0/temp",
        "NVIDIA GeForce RTX 3090",
        K::Temperature,
        "GPU core",
        40.0,
    );
    let igpu = r(
        "d3dkmt/pci-0-2-0/temp",
        "AMD Radeon(TM) Graphics",
        K::Temperature,
        "GPU",
        40.0,
    );
    let none = BTreeMap::new();
    let one = find(&[a.clone(), igpu.clone(), w.clone()], &[], &none);
    assert_eq!(
        part_of(&one, "wireview/S/power"),
        "gpu:pci-1-0-0",
        "the integrated GPU doesn't count"
    );
    assert!(one.part("gpu:pci-0-2-0").unwrap().integrated);
    let two = find(&[a.clone(), b.clone(), w.clone()], &[], &none);
    assert_eq!(part_of(&two, "wireview/S/power"), "src:wireview/S");
    assert_eq!(two.part("src:wireview/S").unwrap().kind, PartKind::Power);
    // The user says.
    let chosen = BTreeMap::from([("wireview/S".to_string(), "gpu:pci-2-0-0".to_string())]);
    let mine = find(&[a, b, w], &[], &chosen);
    assert_eq!(part_of(&mine, "wireview/S/power"), "gpu:pci-2-0-0");
    let g = mine.groups.iter().find(|g| g.key == "wireview/S").unwrap();
    assert_eq!(
        (g.auto.as_str(), g.chosen.as_deref()),
        ("src:wireview/S", Some("gpu:pci-2-0-0"))
    );
}

/// "Belongs to" another part, "On its own" and back to "As Candela decides".
#[test]
fn the_users_choices() {
    let (readings, devices) = pc();
    let mut chosen = BTreeMap::new();
    chosen.insert("hwmon/kraken3-hid-3-1".to_string(), OWN.to_string());
    chosen.insert("candela/virtual:mouse".to_string(), "board".to_string());
    // A part that isn't there now: Candela decides meanwhile.
    chosen.insert(
        "hwmon/spd5118-i2c-1-51".to_string(),
        "gpu:pci-9-0-0".to_string(),
    );
    // The calculated sensors stay where they are.
    chosen.insert("calc".to_string(), "cpu".to_string());
    let parts = find(&readings, &devices, &chosen);
    assert_eq!(
        part_of(&parts, "hwmon/kraken3-hid-3-1/temp1"),
        "src:hwmon/kraken3-hid-3-1"
    );
    assert_eq!(
        parts.part("src:hwmon/kraken3-hid-3-1").unwrap().name,
        "NZXT Kraken Elite #2"
    );
    assert_eq!(
        parts.part("dev:hid:kraken").unwrap().name,
        "NZXT Kraken Elite #1"
    );
    assert_eq!(
        part_of(&parts, "candela/virtual:mouse/update_rate"),
        "board"
    );
    assert!(parts.part("dev:virtual:mouse").is_none());
    assert_eq!(part_of(&parts, "hwmon/spd5118-i2c-1-51/temp1"), "memory");
    assert_eq!(part_of(&parts, "calc/delta"), "calculated");
    assert!(
        !parts
            .groups
            .iter()
            .find(|g| g.key == "calc")
            .unwrap()
            .movable
    );
    // Without the choices, as before.
    let back = find(&readings, &devices, &BTreeMap::new());
    assert_eq!(
        part_of(&back, "hwmon/kraken3-hid-3-1/temp1"),
        "dev:hid:kraken"
    );
    assert_eq!(
        back.part("dev:hid:kraken").unwrap().name,
        "NZXT Kraken Elite"
    );
}

/// Two cards of one model are numbered; a lighting device whose model two
/// cards share stays a part of its own.
#[test]
fn cards_of_one_model() {
    let readings = vec![
        r(
            "nvml/pci-1-0-0/temp",
            "NVIDIA GeForce RTX 3090",
            K::Temperature,
            "GPU core",
            50.0,
        ),
        r(
            "nvml/pci-2-0-0/temp",
            "NVIDIA GeForce RTX 3090",
            K::Temperature,
            "GPU core",
            40.0,
        ),
        r(
            "candela/virtual:gpu/update_rate",
            "RTX 3090 lights",
            K::Other,
            "Update rate",
            60.0,
        ),
        r(
            "candela/asus_ene_gpu:pci-02:00.0/update_rate",
            "ASUS RTX 3090",
            K::Other,
            "Update rate",
            60.0,
        ),
    ];
    let devices = [
        dev("virtual:gpu", "RTX 3090 lights", DeviceKind::Gpu),
        dev("asus_ene_gpu:pci-02:00.0", "ASUS RTX 3090", DeviceKind::Gpu),
    ];
    let parts = find(&readings, &devices, &BTreeMap::new());
    assert_eq!(
        part_of(&parts, "candela/virtual:gpu/update_rate"),
        "dev:virtual:gpu"
    );
    assert_eq!(
        part_of(&parts, "candela/asus_ene_gpu:pci-02:00.0/update_rate"),
        "gpu:pci-2-0-0"
    );
    assert_eq!(
        parts.part("gpu:pci-1-0-0").unwrap().name,
        "NVIDIA GeForce RTX 3090"
    );
    assert_eq!(parts.part("gpu:pci-2-0-0").unwrap().name, "ASUS RTX 3090");
}

/// The headline is the most direct measurement; the cable and the connector are
/// compared, the board power is shown but never marked.
#[test]
fn power_sources_order_and_margin() {
    let wv = r(
        "wireview/S/power",
        "WireView Pro II",
        K::Power,
        "Total power",
        412.0,
    );
    let asus = r(
        "asus_power/pci-1-0-0/power",
        "ROG Astral",
        K::Power,
        "Connector power",
        409.0,
    );
    let board = r(
        "nvml/pci-1-0-0/power",
        "RTX 5090",
        K::Power,
        "Board power",
        440.0,
    );
    let limit = r(
        "nvml/pci-1-0-0/power_limit",
        "RTX 5090",
        K::Power,
        "Power limit",
        600.0,
    );
    let pin = r(
        "asus_power/pci-1-0-0/pin1_power",
        "ROG Astral",
        K::Power,
        "Pin 1 power",
        68.0,
    );
    let p = power([
        (&board, "NVML"),
        (&limit, "NVML"),
        (&asus, "Power Detector+"),
        (&wv, "WireView"),
        (&pin, "Power Detector+"),
    ])
    .unwrap();
    assert_eq!(p.headline, "wireview/S/power");
    assert_eq!(p.value, 412.0);
    let order: Vec<Measures> = p.sources.iter().map(|s| s.measures).collect();
    assert_eq!(
        order,
        [Measures::Cable, Measures::Connector, Measures::Board]
    );
    assert_eq!(p.margin_w, Some(3.0));
    assert!(!p.too_far);
    let asus_s = &p.sources[1];
    assert_eq!(asus_s.delta_w, Some(-3.0));
    assert!((asus_s.delta_pct.unwrap() + 0.728).abs() < 0.01);
    assert!(asus_s.same);
    assert_eq!(asus_s.allowed_w, Some(412.0 * 0.05));
    let board_s = &p.sources[2];
    assert_eq!(
        (board_s.same, board_s.too_far, board_s.delta_w),
        (false, false, Some(28.0))
    );

    // Too far apart: more than 5 % and 10 W.
    let low = r(
        "asus_power/pci-1-0-0/power",
        "ROG Astral",
        K::Power,
        "Connector power",
        380.0,
    );
    let p = power([(&low, "Power Detector+"), (&wv, "WireView")]).unwrap();
    assert!(p.too_far);
    assert!(p.sources[1].too_far);
    // At idle a 6 W gap is within the 10 W.
    let (a, b) = (
        r(
            "wireview/S/power",
            "WireView",
            K::Power,
            "Total power",
            30.0,
        ),
        r(
            "asus_power/pci-1-0-0/power",
            "ROG",
            K::Power,
            "Connector power",
            24.0,
        ),
    );
    assert!(
        !power([(&a, "WireView"), (&b, "Power Detector+")])
            .unwrap()
            .too_far
    );
    // Without the WireView the connector is the headline; the driver's alone is too.
    assert_eq!(
        power([(&board, "NVML"), (&asus, "Power Detector+")])
            .unwrap()
            .headline,
        "asus_power/pci-1-0-0/power"
    );
    let only = power([(&board, "NVML")]).unwrap();
    assert_eq!(
        (only.headline.as_str(), only.margin_w),
        ("nvml/pci-1-0-0/power", None)
    );
    assert!(power([(&limit, "NVML")]).is_none());
}

/// The key figures come from the friendly signals where they take this part's
/// reading, else by name; a card's power is its headline.
#[test]
fn key_figures() {
    let (readings, devices) = pc();
    let parts = find(&readings, &devices, &wireview_on_5090());
    let from: HashMap<String, Vec<String>> = candela_sensors::alias_sources(&readings)
        .into_iter()
        .collect();
    let of = |key: &str| -> Vec<&SensorReading> {
        readings
            .iter()
            .filter(|x| parts.of(&x.id).is_some_and(|(p, _)| p.key == key))
            .collect()
    };
    let card = of("gpu:pci-1-0-0");
    let pw = power(card.iter().map(|r| (*r, "x")));
    let f = figures(PartKind::GraphicsCard, &card, &from, pw.as_ref());
    let roles: Vec<(&str, &str, &str)> = f
        .iter()
        .map(|f| (f.role, f.id.as_str(), f.history.as_str()))
        .collect();
    assert_eq!(
        roles,
        [
            ("temperature", "nvml/pci-1-0-0/temp", "gpu.temp"),
            ("load", "nvml/pci-1-0-0/load", "gpu.load"),
            ("power", "wireview/DEMO1/power", "wireview.power"),
        ]
    );
    // The second card: no friendly signal is its, so its own names.
    let second = of("gpu:pci-2-0-0");
    let f = figures(PartKind::GraphicsCard, &second, &from, None);
    assert_eq!(f[0].history, "sensor:nvml/pci-2-0-0/temp");
    let cpu = of("cpu");
    let f = figures(PartKind::Processor, &cpu, &from, None);
    let roles: Vec<&str> = f.iter().map(|f| f.history.as_str()).collect();
    assert_eq!(roles, ["cpu.temp", "cpu.load", "cpu.clock"]);
    let mem = of("memory");
    let f = figures(PartKind::Memory, &mem, &from, None);
    assert_eq!(
        f.iter().map(|f| f.role).collect::<Vec<_>>(),
        ["load", "used"]
    );
}

/// Update rates: off, they aren't listed and a device with nothing else isn't
/// a part; on, each sits in its device's part. Their ids don't change.
#[test]
fn update_rates_hidden_and_shown() {
    let (readings, devices) = pc();
    let without: Vec<SensorReading> = readings
        .iter()
        .filter(|r| !is_update_rate(&r.id))
        .cloned()
        .collect();
    let off = find(&without, &devices, &BTreeMap::new());
    assert!(off.part("dev:virtual:mouse").is_none());
    assert!(
        !off.part("gpu:pci-1-0-0")
            .unwrap()
            .sources
            .contains(&"Candela")
    );
    // Its name then comes from Power Detector+, the board's.
    assert_eq!(
        off.part("gpu:pci-1-0-0").unwrap().name,
        "ROG Astral RTX 5090 OC"
    );
    let on = find(&readings, &devices, &BTreeMap::new());
    assert_eq!(
        part_of(&on, "candela/virtual:mouse/update_rate"),
        "dev:virtual:mouse"
    );
    assert!(is_update_rate("candela/virtual:gpu/update_rate"));
    assert!(!is_update_rate("candela/virtual:gpu/fps"));
}

#[test]
fn choices_checked_and_cleaned() {
    let ok = BTreeMap::from([("wireview/S1".to_string(), OWN.to_string()), ("hwmon/nct6799".to_string(), "board".to_string())]);
    assert!(check(&ok).is_ok());
    for (group, part) in [("", OWN), ("calc", "cpu"), (" x", OWN), ("x", "own "), ("x", ""), ("a\nb", OWN)] {
        assert!(check_choice(group, part).is_err(), "{group:?} {part:?}");
    }
    assert!(check_choice(&"g".repeat(MAX_KEY), OWN).is_ok());
    assert!(check_choice(&"g".repeat(MAX_KEY + 1), OWN).is_err());
    let many: BTreeMap<String, String> = (0..=MAX_CHOICES).map(|i| (format!("g{i:03}"), OWN.to_string())).collect();
    assert!(check(&many).unwrap_err().contains("at most"));

    // Loading drops what the API would refuse, and keeps the rest.
    let mut file = ok.clone();
    file.insert("calc".into(), "cpu".into());
    file.insert(" spaced".into(), OWN.into());
    file.insert("long".into(), "p".repeat(MAX_KEY + 1));
    let mut dropped = clean(&mut file);
    dropped.sort();
    assert_eq!(dropped, [" spaced", "calc", "long"]);
    assert_eq!(file, ok);
    let mut file = many;
    assert_eq!(clean(&mut file).len(), 1);
    assert_eq!(file.len(), MAX_CHOICES);
    assert!(check(&file).is_ok());
}

/// Two RTX 3090 of one model on 01:00.0 and 02:00.0, named alike by every
/// source, and an RX 7900 XTX on 0c:00.0: what Linux and Windows would show,
/// with a WireView, lighting and LibreHardwareMonitor's and HWiNFO's GPUs too.
fn two_of_a_kind() -> (Vec<SensorReading>, Vec<DeviceFacts>) {
    let nv = "NVIDIA GeForce RTX 3090";
    let amd = "AMD Radeon RX 7900 XTX";
    let readings = vec![
        r("nvml/pci-1-0-0/temp", nv, K::Temperature, "GPU core", 61.0),
        r("nvml/pci-1-0-0/load", nv, K::Load, "GPU core", 90.0),
        r("nvml/pci-1-0-0/power", nv, K::Power, "Board power", 330.0),
        r("nvml/pci-2-0-0/temp", nv, K::Temperature, "GPU core", 44.0),
        r("nvml/pci-2-0-0/load", nv, K::Load, "GPU core", 5.0),
        r("nvml/pci-2-0-0/power", nv, K::Power, "Board power", 31.0),
        // Windows' GPU counters, the same names again.
        r("d3dkmt/pci-1-0-0/load", nv, K::Load, "GPU 3D", 88.0),
        r("d3dkmt/pci-2-0-0/load", nv, K::Load, "GPU 3D", 4.0),
        // ASUS Power Detector+ on the second card only.
        r("asus_power/pci-2-0-0/power", "ROG Strix RTX 3090", K::Power, "Connector power", 25.0),
        r("hwmon/amdgpu-pci-0c00/temp1", amd, K::Temperature, "edge", 50.0),
        r("adl/pci-12-0-0/hotspot", amd, K::Temperature, "Hot spot", 62.0),
        r("wireview/S/power", "WireView Pro II", K::Power, "Total power", 300.0),
        r("hwmon/wireviewd-hid-1-2/power1", "WireView Pro II", K::Power, "Total power", 300.0),
        // Lighting: one by its PCI place, one by its model alone.
        r("candela/asus_ene_gpu:pci-01:00.0/update_rate", "ASUS RTX 3090", K::Other, "Update rate", 60.0),
        r("candela/virtual:gpu/update_rate", "RTX 3090 lights", K::Other, "Update rate", 60.0),
        // Programs that read GPUs without their PCI place.
        r("lhm/gpu-nvidia/0/temperature/0", nv, K::Temperature, "GPU Core", 61.0),
        r("lhm/gpu-nvidia/1/temperature/0", nv, K::Temperature, "GPU Core", 44.0),
        r("hwinfo/gpu0/temp", &format!("GPU [#0]: {nv}"), K::Temperature, "GPU Temperature", 61.0),
        r("hwmon/k10temp-pci-00c3/temp1", "AMD Ryzen 9 7950X3D", K::Temperature, "Tctl", 55.0),
        r("hwmon/kraken3-hid-3-1/temp1", "NZXT Kraken Elite", K::Temperature, "Coolant", 31.0),
    ];
    let devices = vec![
        dev("asus_ene_gpu:pci-01:00.0", "ASUS RTX 3090", DeviceKind::Gpu),
        dev("virtual:gpu", "RTX 3090 lights", DeviceKind::Gpu),
        dev("hid:kraken", "NZXT Kraken Elite", DeviceKind::Cooler),
    ];
    (readings, devices)
}

fn ids_of<'a>(parts: &Parts, readings: &'a [SensorReading], key: &str) -> Vec<&'a str> {
    readings
        .iter()
        .filter(|x| part_of(parts, &x.id) == key)
        .map(|x| x.id.as_str())
        .collect()
}

/// Two cards of one model are two parts, each with its own readings from
/// every source; nothing that can't say which card it reads joins either.
#[test]
fn two_cards_of_one_model_stay_apart() {
    let (readings, devices) = two_of_a_kind();
    let parts = find(&readings, &devices, &BTreeMap::new());
    let cards: Vec<&str> = parts
        .parts
        .iter()
        .filter(|p| p.kind == PartKind::GraphicsCard && p.pci.is_some())
        .map(|p| p.key.as_str())
        .collect();
    assert_eq!(cards, ["gpu:pci-1-0-0", "gpu:pci-2-0-0", "gpu:pci-12-0-0"]);
    assert_eq!(
        ids_of(&parts, &readings, "gpu:pci-1-0-0"),
        [
            "nvml/pci-1-0-0/temp",
            "nvml/pci-1-0-0/load",
            "nvml/pci-1-0-0/power",
            "d3dkmt/pci-1-0-0/load",
            "candela/asus_ene_gpu:pci-01:00.0/update_rate"
        ]
    );
    assert_eq!(
        ids_of(&parts, &readings, "gpu:pci-2-0-0"),
        [
            "nvml/pci-2-0-0/temp",
            "nvml/pci-2-0-0/load",
            "nvml/pci-2-0-0/power",
            "d3dkmt/pci-2-0-0/load",
            "asus_power/pci-2-0-0/power"
        ]
    );
    assert_eq!(
        ids_of(&parts, &readings, "gpu:pci-12-0-0"),
        ["hwmon/amdgpu-pci-0c00/temp1", "adl/pci-12-0-0/hotspot"]
    );
    // Told apart by their address, not numbered; the titles say where.
    let (a, b) = (parts.part("gpu:pci-1-0-0").unwrap(), parts.part("gpu:pci-2-0-0").unwrap());
    assert_eq!(a.name, "ASUS RTX 3090", "named by its lighting");
    assert_eq!(b.name, "ROG Strix RTX 3090", "named by Power Detector+");
    assert_eq!((a.pci.as_deref(), b.pci.as_deref()), (Some("01:00.0"), Some("02:00.0")));
    assert!(parts.several_cards);
    assert_eq!(parts.title(b), "ROG Strix RTX 3090 · 02:00.0");
    assert_eq!(parts.part("gpu:pci-12-0-0").unwrap().pci.as_deref(), Some("0c:00.0"));
    // The sources without a PCI place wait for the user: the WireView (both
    // ways it is read), the lighting known by its model alone, and
    // LibreHardwareMonitor's and HWiNFO's GPUs.
    for group in [
        "wireview/S",
        "hwmon/wireviewd-hid-1-2",
        "candela/virtual:gpu",
        "lhm/gpu-nvidia/0",
        "lhm/gpu-nvidia/1",
        "hwinfo/gpu0",
    ] {
        let g = parts.groups.iter().find(|g| g.key == group).unwrap();
        assert!(g.part == g.auto && !g.part.starts_with("gpu:"), "{group}: {}", g.part);
        assert!(g.pick, "{group}");
        assert!(g.targets.contains(&"gpu:pci-1-0-0".to_string()), "{group}");
        assert!(g.targets.contains(&"gpu:pci-2-0-0".to_string()), "{group}");
        assert!(parts.part(&g.part).unwrap().unplaced, "{group}");
    }
    // LibreHardwareMonitor's two are numbered: they have no address.
    assert_eq!(parts.part("src:lhm/gpu-nvidia/0").unwrap().name, "NVIDIA GeForce RTX 3090 #1");
    // Each card's key figures and power are its own.
    let from: HashMap<String, Vec<String>> = candela_sensors::alias_sources(&readings).into_iter().collect();
    for (key, pci) in [("gpu:pci-1-0-0", "pci-1-0-0"), ("gpu:pci-2-0-0", "pci-2-0-0")] {
        let list: Vec<&SensorReading> = readings.iter().filter(|x| part_of(&parts, &x.id) == key).collect();
        let pw = power(list.iter().map(|r| (*r, "x")));
        let f = figures(PartKind::GraphicsCard, &list, &from, pw.as_ref());
        assert!(f.len() >= 3, "{key}: {f:?}");
        assert!(f.iter().all(|f| f.id.contains(pci)), "{key}: {f:?}");
    }
    // A history name points at its own card.
    let view = View {
        entries: Vec::new(),
        parts: parts.clone(),
        from,
        rates: true,
    };
    let (p, _) = of_history_name(&view, "sensor:nvml/pci-2-0-0/temp");
    assert_eq!(p.map(|p| p.key.as_str()), Some("gpu:pci-2-0-0"));
}

/// With one discrete card (and an integrated one) everything joins it, and the
/// title is its name alone.
#[test]
fn one_card_takes_what_has_no_address() {
    let (readings, devices) = two_of_a_kind();
    let one: Vec<SensorReading> = readings.into_iter().filter(|x| !x.id.contains("pci-2-0-0") && !x.id.contains("amdgpu") && !x.id.starts_with("adl/") && !x.id.contains("gpu-nvidia/1")).collect();
    let parts = find(&one, &devices, &BTreeMap::new());
    for id in ["wireview/S/power", "candela/virtual:gpu/update_rate", "lhm/gpu-nvidia/0/temperature/0", "hwinfo/gpu0/temp"] {
        assert_eq!(part_of(&parts, id), "gpu:pci-1-0-0", "{id}");
    }
    assert!(!parts.several_cards);
    let card = parts.part("gpu:pci-1-0-0").unwrap();
    assert_eq!(parts.title(card), card.name);
    assert!(parts.groups.iter().all(|g| !g.pick));
}

/// The user's names stick to a card of the model they were given to; the
/// cards come in the user's order.
#[test]
fn names_and_order_of_the_cards() {
    let (readings, devices) = two_of_a_kind();
    let cards = GraphicsCards {
        names: BTreeMap::from([
            ("gpu:pci-2-0-0".to_string(), CardName { name: "Bottom".into(), model: "rtx 3090".into() }),
            // Given to an RX 7900 XTX that was in 01:00.0 before: not this card's.
            ("gpu:pci-1-0-0".to_string(), CardName { name: "Old".into(), model: "rx 7900 xtx".into() }),
            // A card that isn't there: harmless.
            ("gpu:pci-9-0-0".to_string(), CardName { name: "Gone".into(), model: String::new() }),
        ]),
        order: vec!["gpu:pci-12-0-0".into(), "gpu:pci-9-0-0".into()],
        as_one: false,
    };
    let refs: Vec<&SensorReading> = readings.iter().collect();
    let parts = Parts::find(&refs, &devices, &BTreeMap::new(), &cards);
    let b = parts.part("gpu:pci-2-0-0").unwrap();
    assert_eq!((b.name.as_str(), b.auto_name.as_deref()), ("Bottom", Some("ROG Strix RTX 3090")));
    assert_eq!(parts.title(b), "Bottom · 02:00.0");
    let a = parts.part("gpu:pci-1-0-0").unwrap();
    assert_eq!((a.name.as_str(), a.auto_name.as_deref()), ("ASUS RTX 3090", None));
    let order: Vec<&str> = parts.parts.iter().filter(|p| p.kind == PartKind::GraphicsCard && p.pci.is_some()).map(|p| p.key.as_str()).collect();
    assert_eq!(order, ["gpu:pci-12-0-0", "gpu:pci-1-0-0", "gpu:pci-2-0-0"]);
    // The model a name is kept with.
    assert_eq!(card_model("NVIDIA GeForce RTX 3090"), "rtx 3090");
    assert_eq!(card_model("Demo NVIDIA GPU"), "");
    assert_eq!(cards.name_of("gpu:pci-2-0-0", "Demo NVIDIA GPU"), Some("Bottom"), "a name without a model doesn't tell");
}

/// "Belongs to" offers parts of the source's kind only.
#[test]
fn belongs_to_offers_parts_of_its_kind() {
    let (readings, devices) = two_of_a_kind();
    let parts = find(&readings, &devices, &BTreeMap::new());
    let targets = |group: &str| parts.groups.iter().find(|g| g.key == group).unwrap().targets.clone();
    // A card's own source: the other cards (and the GPUs read without an address).
    let nv = targets("nvml/pci-1-0-0");
    assert!(nv.iter().all(|k| parts.part(k).unwrap().kind == PartKind::GraphicsCard), "{nv:?}");
    assert!(!nv.contains(&"gpu:pci-1-0-0".to_string()));
    // The cooler's chip: devices, never the processor or a card.
    let chip = targets("hwmon/kraken3-hid-3-1");
    assert!(!chip.iter().any(|k| k == "cpu" || k.starts_with("gpu:")), "{chip:?}");
    // The processor's sensor: nothing else (no other processor).
    assert!(targets("hwmon/k10temp-pci-00c3").is_empty());
    // A choice made stays listed.
    let chosen = BTreeMap::from([("hwmon/kraken3-hid-3-1".to_string(), "cpu".to_string())]);
    let moved = find(&readings, &devices, &chosen);
    assert!(moved.groups.iter().find(|g| g.key == "hwmon/kraken3-hid-3-1").unwrap().targets.contains(&"cpu".to_string()));
}

#[test]
fn card_settings_checked_and_cleaned() {
    assert_eq!(card_pci("gpu:pci-1-0-0"), Some((1, 0, 0)));
    assert_eq!(card_pci("gpu:pci-255-31-7"), Some((255, 31, 7)));
    for bad in ["gpu:pci-256-0-0", "gpu:pci-1-32-0", "gpu:pci-1-0-8", "gpu:pci-01-0-0", "gpu:pci-1-0", "cpu", "gpu:pci-1-0-0-0"] {
        assert_eq!(card_pci(bad), None, "{bad}");
    }
    let name = |n: &str| CardName { name: n.into(), model: "rtx 3090".into() };
    let ok = GraphicsCards {
        names: BTreeMap::from([("gpu:pci-1-0-0".to_string(), name("Top"))]),
        order: vec!["gpu:pci-2-0-0".into(), "gpu:pci-1-0-0".into()],
        as_one: true,
    };
    assert!(check_cards(&ok).is_ok());
    let bad = |f: &dyn Fn(&mut GraphicsCards)| {
        let mut c = ok.clone();
        f(&mut c);
        check_cards(&c).is_err()
    };
    assert!(bad(&|c| { c.names.insert("x".into(), name("A")); }));
    assert!(bad(&|c| { c.names.insert("gpu:pci-3-0-0".into(), name(" A")); }));
    assert!(bad(&|c| { c.names.insert("gpu:pci-3-0-0".into(), name("")); }));
    assert!(bad(&|c| { c.names.insert("gpu:pci-3-0-0".into(), name(&"n".repeat(MAX_CARD_NAME + 1))); }));
    assert!(bad(&|c| { c.names.insert("gpu:pci-3-0-0".into(), name("a\nb")); }));
    assert!(bad(&|c| c.order.push("gpu:pci-2-0-0".into())));
    assert!(bad(&|c| c.order = (0..=MAX_CARDS).map(|i| format!("gpu:pci-{i}-0-0")).collect()));
    assert!(check_card_name(&"é".repeat(MAX_CARD_NAME)).is_ok());

    let mut file = ok.clone();
    file.names.insert("cpu".into(), name("x"));
    file.names.insert("gpu:pci-4-0-0".into(), name(" spaced"));
    file.order.push("gpu:pci-2-0-0".into());
    file.order.push("nope".into());
    let dropped = clean_cards(&mut file);
    assert_eq!(dropped.len(), 4, "{dropped:?}");
    assert_eq!(file, ok);
    // Stored as the settings file has it; an empty one isn't written.
    assert!(GraphicsCards::default().is_empty());
    let json = serde_json::to_value(&ok).unwrap();
    assert_eq!(json["names"]["gpu:pci-1-0-0"], serde_json::json!({ "name": "Top", "model": "rtx 3090" }));
    let back: GraphicsCards = serde_json::from_value(json).unwrap();
    assert_eq!(back, ok);
}

/// A drive's own readings, its hwmon chip and HWiNFO's of the same model are one
/// part; the volumes are another.
#[test]
fn a_drives_sources_are_one_part() {
    let t = K::Temperature;
    let mut readings = vec![
        r("drive/acme_ssd_2tb-1a2b3c4d/read", "ACME SSD 2TB", K::Throughput, "Read", 1.0),
        r("drive/disk_8tb-99aabbcc/temp", "Disk 8TB", t, "Temperature", 36.0),
        r("hwmon/nvme-pci-0300/temp1", "ACME SSD 2TB", t, "Composite", 41.0),
        r("hwmon/nvme-pci-0300/temp1_max", "ACME SSD 2TB", t, "Temperature limit", 82.0),
        r("hwinfo/f0000500-0/1", "S.M.A.R.T.: Disk 8TB (X)", t, "Drive Temperature", 36.0),
        r("volume/c/used", "Volumes", K::Load, "C: used", 70.0),
        r("volume/d/used", "Volumes", K::Load, "D: used", 20.0),
    ];
    let parts = find(&readings, &[], &BTreeMap::new());
    let ssd = "drive:acme_ssd_2tb-1a2b3c4d";
    assert_eq!(part_of(&parts, "hwmon/nvme-pci-0300/temp1"), ssd);
    assert_eq!(part_of(&parts, "hwinfo/f0000500-0/1"), "drive:disk_8tb-99aabbcc");
    assert_eq!((part_of(&parts, "volume/c/used"), part_of(&parts, "volume/d/used")), ("volumes", "volumes"));
    let names: Vec<(&str, PartKind)> = parts.parts.iter().map(|p| (p.name.as_str(), p.kind)).collect();
    assert_eq!(names, [("ACME SSD 2TB", PartKind::Storage), ("Disk 8TB", PartKind::Storage), ("Volumes", PartKind::Storage)]);
    let list: Vec<&SensorReading> = readings.iter().filter(|r| part_of(&parts, &r.id) == ssd).collect();
    let f = figures(PartKind::Storage, &list, &HashMap::new(), None);
    assert_eq!(f.iter().map(|f| (f.role, f.id.as_str())).collect::<Vec<_>>(), [("temperature", "hwmon/nvme-pci-0300/temp1"), ("read", "drive/acme_ssd_2tb-1a2b3c4d/read")], "not its limit");
    // The user may move HWiNFO's to the other drive, not to the volumes.
    let g = parts.groups.iter().find(|g| g.key == "hwinfo/f0000500-0").unwrap();
    assert_eq!(g.targets, [ssd]);

    // Two of one model: hwmon's chips have the same numbers, HWiNFO's can't be told.
    readings.push(r("drive/acme_ssd_2tb-5e6f7a8b/read", "ACME SSD 2TB #2", K::Throughput, "Read", 1.0));
    readings.push(r("hwmon/nvme-pci-0400/temp1", "ACME SSD 2TB #2", t, "Composite", 43.0));
    readings.push(r("hwinfo/f0000500-1/1", "S.M.A.R.T.: ACME SSD 2TB (Y)", t, "Drive Temperature", 41.0));
    let parts = find(&readings, &[], &BTreeMap::new());
    assert_eq!(part_of(&parts, "hwmon/nvme-pci-0300/temp1"), ssd);
    assert_eq!(part_of(&parts, "hwmon/nvme-pci-0400/temp1"), "drive:acme_ssd_2tb-5e6f7a8b");
    assert_eq!(part_of(&parts, "hwinfo/f0000500-1/1"), "src:hwinfo/f0000500-1");
}

/// Each adapter is a part with its two speeds. The one reading a signal takes keeps that
/// signal's history; a share of its limit never stands for a temperature.
#[test]
fn network_adapters_are_parts_and_figures_keep_their_own_history() {
    let readings = [
        r("net/ens18/down", "Ethernet (ens18)", K::Throughput, "Download", 94.0),
        r("net/ens18/up", "Ethernet (ens18)", K::Throughput, "Upload", 2.0),
        r("lhm/nic/0/throughput/7", "Ethernet", K::Throughput, "Upload Speed", 0.2),
        r("drive/x-1/temp", "X", K::Temperature, "Temperature", 40.0),
    ];
    let parts = find(&readings, &[], &BTreeMap::new());
    assert_eq!(part_of(&parts, "net/ens18/up"), "net:ens18");
    assert_eq!(parts.parts.iter().filter(|p| p.kind == PartKind::Network).count(), 2);
    let from: HashMap<String, Vec<String>> = candela_sensors::alias_sources(&readings).into_iter().collect();
    assert_eq!(from["disk.temp_load"], ["drive/x-1/temp"]);
    let net: Vec<&SensorReading> = readings[..2].iter().collect();
    let seen: Vec<(&str, String)> = figures(PartKind::Network, &net, &from, None).into_iter().map(|f| (f.role, f.history)).collect();
    assert_eq!(seen, [("down", "net.down".to_string()), ("up", "net.up".to_string())]);
    for _ in 0..20 {
        let from: HashMap<String, Vec<String>> = candela_sensors::alias_sources(&readings).into_iter().collect();
        assert_eq!(figures(PartKind::Storage, &[&readings[3]], &from, None)[0].history, "disk.temp");
    }

    // What several do together belongs to none of them.
    let mut readings = readings.to_vec();
    readings.push(r("net/wlan0/down", "Wi-Fi (wlan0)", K::Throughput, "Download", 1.0));
    let from = candela_sensors::alias_sources(&readings).into_iter().collect();
    let view = View { entries: Vec::new(), parts: find(&readings, &[], &BTreeMap::new()), from, rates: false };
    let part = |name: &str| of_history_name(&view, name).0.map(|p| p.key.as_str());
    assert_eq!((part("net.down"), part("net.up"), part("disk.temp")), (None, Some("net:ens18"), Some("drive:x-1")));
}

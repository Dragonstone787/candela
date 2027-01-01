//! Readings merged by part over HTTP: each reading's part, the parts with their
//! sources and a card's power, the user's choice and back, update rates with the
//! developer setting.

use super::{BAD, FORBIDDEN, OK, TestApp};
use crate::state::{SensorEntry, lock};
use candela_core::{SensorKind as K, SensorReading};
use serde_json::{Value, json};

fn fill(app: &TestApp) {
    let mut table = lock(&app.state.sensors);
    for r in [
        SensorReading::new(
            "system/cpu/load",
            "AMD Ryzen 9 7950X3D",
            K::Load,
            "CPU total",
            12.0,
        ),
        SensorReading::new(
            "nvml/pci-1-0-0/temp",
            "NVIDIA GeForce RTX 5090",
            K::Temperature,
            "GPU core",
            61.0,
        ),
        SensorReading::new(
            "nvml/pci-1-0-0/power",
            "NVIDIA GeForce RTX 5090",
            K::Power,
            "Board power",
            430.0,
        ),
        SensorReading::new(
            "asus_power/pci-1-0-0/power",
            "ROG Astral RTX 5090 OC",
            K::Power,
            "Connector power",
            409.0,
        ),
        SensorReading::new(
            "wireview/S1/power",
            "WireView Pro II",
            K::Power,
            "Total power",
            412.0,
        ),
        SensorReading::new(
            "candela/virtual:gpu/update_rate",
            "ROG Astral GeForce RTX 5090 OC",
            K::Other,
            "Update rate",
            60.0,
        ),
        SensorReading::new(
            "candela/virtual:mouse/update_rate",
            "ROG Harpe II Extreme Edition 20",
            K::Other,
            "Update rate",
            60.0,
        ),
    ] {
        let e = SensorEntry::new(r);
        table.entries.insert(e.reading.id.clone(), (e, 0));
    }
}

fn reading<'a>(v: &'a Value, id: &str) -> Option<&'a Value> {
    v["readings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
}

fn part<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["key"] == key)
}

#[tokio::test]
async fn readings_merge_by_part_and_the_user_can_move_them() {
    let app = TestApp::new("sensor-parts");
    fill(&app);
    let v = app.get("/api/sensors").await;
    // The card's three sources are one part; each reading says its source.
    for id in [
        "nvml/pci-1-0-0/temp",
        "asus_power/pci-1-0-0/power",
        "wireview/S1/power",
    ] {
        assert_eq!(
            reading(&v, id).unwrap()["part"]["key"],
            "gpu:pci-1-0-0",
            "{id}"
        );
    }
    assert_eq!(
        reading(&v, "wireview/S1/power").unwrap()["part"]["source"],
        "WireView"
    );
    assert_eq!(
        reading(&v, "system/cpu/load").unwrap()["hardware"],
        "AMD Ryzen 9 7950X3D",
        "the fields of before stay"
    );
    let card = part(&v, "gpu:pci-1-0-0").unwrap();
    assert_eq!(card["kind"], "graphics_card");
    assert_eq!(
        card["sources"],
        json!(["NVML", "Power Detector+", "WireView"])
    );
    assert_eq!(card["power"]["headline"], "wireview/S1/power");
    assert_eq!(card["power"]["margin_w"], 3.0);
    assert_eq!(card["power"]["too_far"], false);
    assert_eq!(card["figures"][0]["role"], "temperature");
    // Update rates are off: not listed, and a mouse with nothing else is no part.
    assert_eq!(v["update_rates"], false);
    assert!(reading(&v, "candela/virtual:mouse/update_rate").is_none());
    assert!(part(&v, "dev:virtual:mouse").is_none());
    assert!(
        v["sources"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["name"] != "update rates")
    );

    // "On its own", from this PC only, then back.
    let body = json!({ "group": "wireview/S1", "part": "own" });
    assert_eq!(
        app.lan_call("PUT", "/api/sensors/parts", Some(body.clone()))
            .await
            .0,
        FORBIDDEN
    );
    let (status, r) = app.send("PUT", "/api/sensors/parts", body).await;
    assert_eq!(status, OK, "{r}");
    let v = app.get("/api/sensors").await;
    assert_eq!(
        reading(&v, "wireview/S1/power").unwrap()["part"]["key"],
        "src:wireview/S1"
    );
    let group = &part(&v, "src:wireview/S1").unwrap()["groups"][0];
    assert_eq!(
        (group["auto"].clone(), group["chosen"].clone()),
        (json!("gpu:pci-1-0-0"), json!("own"))
    );
    assert_eq!(
        lock(&app.state.config)
            .sensor_parts
            .get("wireview/S1")
            .map(String::as_str),
        Some("own"),
        "saved"
    );
    let (status, _) = app
        .send(
            "PUT",
            "/api/sensors/parts",
            json!({ "group": "wireview/S1", "part": null }),
        )
        .await;
    assert_eq!(status, OK);
    let v = app.get("/api/sensors").await;
    assert_eq!(
        reading(&v, "wireview/S1/power").unwrap()["part"]["key"],
        "gpu:pci-1-0-0"
    );
    assert!(lock(&app.state.config).sensor_parts.is_empty());
    // Checked.
    for bad in [
        json!({ "group": "", "part": "own" }),
        json!({ "group": "calc", "part": "cpu" }),
        json!({ "group": "x", "part": "p".repeat(crate::sensor_parts::MAX_KEY + 1) }),
        json!({ "group": "x", "part": "a\nb" }),
        json!({ "group": "x", "part": "own", "more": 1 }),
    ] {
        let status = app.send("PUT", "/api/sensors/parts", bad.clone()).await.0;
        assert!(status == BAD || status.as_u16() == 422, "{bad}: {status}");
    }

    // The developer setting shows the update rates, each with its device's part.
    let (status, r) = app
        .send(
            "PATCH",
            "/api/settings",
            json!({ "developer": { "show_update_rates": true } }),
        )
        .await;
    assert_eq!(status, OK, "{r}");
    let v = app.get("/api/sensors").await;
    assert_eq!(v["update_rates"], true);
    assert_eq!(
        reading(&v, "candela/virtual:gpu/update_rate").unwrap()["part"]["key"],
        "gpu:pci-1-0-0"
    );
    assert_eq!(
        reading(&v, "candela/virtual:mouse/update_rate").unwrap()["part"]["key"],
        "dev:virtual:mouse"
    );
    // Pickers offer them either way, by the same id.
    let signals = app.get("/api/signals").await;
    assert!(
        signals["sensors"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["name"] == "sensor:candela/virtual:mouse/update_rate")
    );
    // And the sensors each friendly signal is read from, as the service chose them.
    assert_eq!(signals["from"]["gpu.temp"], json!(["sensor:nvml/pci-1-0-0/temp"]));
    assert_eq!(signals["from"]["cpu.load"], json!(["sensor:system/cpu/load"]));
}

/// The history says which reading each common name comes from, and its part.
#[tokio::test]
async fn history_names_say_their_reading_and_part() {
    let app = TestApp::new("sensor-parts-history");
    fill(&app);
    {
        let readings: Vec<SensorReading> = lock(&app.state.sensors)
            .entries
            .values()
            .map(|(e, _)| e.reading.clone())
            .collect();
        let mut bus = lock(&app.state.signals);
        for (name, value) in candela_sensors::aliases(&readings) {
            bus.set(name, value);
        }
    }
    let v = app.get("/api/history/readings").await;
    let entry = |name: &str| {
        v["readings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .cloned()
            .unwrap_or(Value::Null)
    };
    assert_eq!(entry("gpu.temp")["from"], json!(["nvml/pci-1-0-0/temp"]));
    assert_eq!(entry("gpu.temp")["part"], "gpu:pci-1-0-0");
    assert_eq!(entry("cpu.load")["part"], "cpu");
    assert_eq!(entry("wireview.power")["part"], "gpu:pci-1-0-0");
}

/// Two cards of one model over HTTP: two parts with their addresses, the
/// WireView waiting for "Belongs to", a name for one card that the GPU list
/// uses too, the order and "as one".
#[tokio::test]
async fn two_cards_of_one_model_named_and_ordered() {
    let app = TestApp::new("sensor-parts-cards");
    {
        let mut table = lock(&app.state.sensors);
        for r in [
            SensorReading::new("nvml/pci-1-0-0/temp", "NVIDIA GeForce RTX 3090", K::Temperature, "GPU core", 61.0),
            SensorReading::new("nvml/pci-2-0-0/temp", "NVIDIA GeForce RTX 3090", K::Temperature, "GPU core", 44.0),
            SensorReading::new("wireview/S1/power", "WireView Pro II", K::Power, "Total power", 300.0),
        ] {
            let e = SensorEntry::new(r);
            table.entries.insert(e.reading.id.clone(), (e, 0));
        }
    }
    let v = app.get("/api/sensors").await;
    let (a, b) = (part(&v, "gpu:pci-1-0-0").unwrap(), part(&v, "gpu:pci-2-0-0").unwrap());
    assert_eq!((a["name"].clone(), b["name"].clone()), (json!("NVIDIA GeForce RTX 3090"), json!("NVIDIA GeForce RTX 3090")));
    assert_eq!((a["pci"].clone(), b["pci"].clone()), (json!("01:00.0"), json!("02:00.0")));
    assert!(b["title"].as_str().unwrap().starts_with("NVIDIA GeForce RTX 3090 · "), "{b}");
    assert_eq!(reading(&v, "nvml/pci-2-0-0/temp").unwrap()["part"]["name"], b["title"]);
    let wv = part(&v, "src:wireview/S1").unwrap();
    assert_eq!(wv["unplaced"], true);
    assert_eq!(wv["groups"][0]["pick"], true);
    assert_eq!(wv["groups"][0]["targets"], json!(["gpu:pci-1-0-0", "gpu:pci-2-0-0"]));
    assert_eq!(v["graphics_cards"], json!({ "as_one": false, "order": [] }));

    // Named, from this PC only; kept with the card's model.
    let body = json!({ "card": "gpu:pci-2-0-0", "name": "Bottom" });
    assert_eq!(app.lan_call("PUT", "/api/sensors/cards", Some(body.clone())).await.0, FORBIDDEN);
    let (status, r) = app.send("PUT", "/api/sensors/cards", body).await;
    assert_eq!(status, OK, "{r}");
    assert_eq!(r["graphics_cards"]["names"]["gpu:pci-2-0-0"], json!({ "name": "Bottom", "model": "rtx 3090" }));
    let (status, r) = app.send("PUT", "/api/sensors/cards", json!({ "order": ["gpu:pci-2-0-0"], "as_one": true })).await;
    assert_eq!(status, OK, "{r}");
    let v = app.get("/api/sensors").await;
    let b = part(&v, "gpu:pci-2-0-0").unwrap();
    assert_eq!((b["name"].clone(), b["auto_name"].clone()), (json!("Bottom"), json!("NVIDIA GeForce RTX 3090")));
    let cards: Vec<&str> = v["parts"].as_array().unwrap().iter().filter(|p| p["kind"] == "graphics_card" && p["pci"].is_string()).map(|p| p["key"].as_str().unwrap()).collect();
    assert_eq!(cards, ["gpu:pci-2-0-0", "gpu:pci-1-0-0"]);
    assert_eq!(v["graphics_cards"], json!({ "as_one": true, "order": ["gpu:pci-2-0-0"] }));
    let saved = lock(&app.state.config).graphics_cards.clone();
    assert_eq!(saved.order, ["gpu:pci-2-0-0"]);
    assert!(saved.as_one);
    // The GPU list (the tests' demo card sits at 01:00.0) by place and part.
    let (status, r) = app.send("PUT", "/api/sensors/cards", json!({ "card": "gpu:pci-1-0-0", "name": "Top" })).await;
    assert_eq!(status, OK, "{r}");
    let gpus = app.get("/api/gpu").await;
    let demo = gpus["gpus"].as_array().unwrap().iter().find(|g| g["id"] == "demo:gpu0").unwrap();
    assert_eq!((demo["name"].clone(), demo["auto_name"].clone(), demo["part"].clone()), (json!("Top"), json!("Demo NVIDIA GPU"), json!("gpu:pci-1-0-0")));
    assert!(demo["place"].is_string());

    // Back to Candela's name; refused: bad keys, names and fields.
    let (status, _) = app.send("PUT", "/api/sensors/cards", json!({ "card": "gpu:pci-2-0-0", "name": null })).await;
    assert_eq!(status, OK);
    assert!(!lock(&app.state.config).graphics_cards.names.contains_key("gpu:pci-2-0-0"));
    for bad in [
        json!({ "card": "cpu", "name": "x" }),
        json!({ "card": "gpu:pci-1-0-0", "name": "x".repeat(crate::sensor_parts::MAX_CARD_NAME + 1) }),
        json!({ "card": "gpu:pci-1-0-0", "name": "a\nb" }),
        json!({ "card": "gpu:pci-9-0-0", "name": "Not here" }),
        json!({ "name": "No card" }),
        json!({ "order": ["gpu:pci-1-0-0", "gpu:pci-1-0-0"] }),
        json!({ "order": ["nope"] }),
        json!({ "as_one": true, "more": 1 }),
    ] {
        let status = app.send("PUT", "/api/sensors/cards", bad.clone()).await.0;
        assert!(status == BAD || status.as_u16() == 422, "{bad}: {status}");
    }
    assert_eq!(lock(&app.state.config).graphics_cards.order, ["gpu:pci-2-0-0"], "unchanged by what was refused");
}

/// Two cards named at the same moment: both names stay (the name waits for a look
/// at the card first).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_cards_named_at_once_keep_both_names() {
    let app = std::sync::Arc::new(TestApp::new("sensor-parts-at-once"));
    {
        let mut table = lock(&app.state.sensors);
        for r in [
            SensorReading::new("nvml/pci-1-0-0/temp", "NVIDIA GeForce RTX 3090", K::Temperature, "GPU core", 61.0),
            SensorReading::new("nvml/pci-2-0-0/temp", "NVIDIA GeForce RTX 3090", K::Temperature, "GPU core", 44.0),
        ] {
            let e = SensorEntry::new(r);
            table.entries.insert(e.reading.id.clone(), (e, 0));
        }
    }
    for round in 0..20 {
        let mut sent = Vec::new();
        for card in ["gpu:pci-1-0-0", "gpu:pci-2-0-0"] {
            let app = std::sync::Arc::clone(&app);
            let body = json!({ "card": card, "name": format!("{card} {round}") });
            sent.push(tokio::spawn(async move { app.send("PUT", "/api/sensors/cards", body).await }));
        }
        for s in sent {
            assert_eq!(s.await.unwrap().0, OK);
        }
        let names = lock(&app.state.config).graphics_cards.names.clone();
        assert_eq!(names.len(), 2, "round {round}: {names:?}");
        assert!(names.values().all(|n| n.name.ends_with(&format!(" {round}"))), "round {round}: {names:?}");
    }
}

//! `GET` and `POST /api/fans/import`: another program's curves listed with
//! their translation and matches, one saved as a shared curve that no channel
//! follows yet, the other program's file left as it was.

use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::fans::import::tests::{Dir, g1_file, g4_file};
use crate::state::lock;
use serde_json::{Value, json};

/// `s` for a query string.
fn query(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn offer<'a>(file: &'a Value, key: &str) -> &'a Value {
    file["offers"].as_array().unwrap().iter().find(|o| o["key"] == key).unwrap_or_else(|| panic!("no offer {key}: {file:#}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_found_curve_is_saved_as_a_shared_curve_and_nothing_else_changes() {
    let dir = Dir::new("api");
    let path = dir.file("Configurations/userConfig.json", &g1_file());
    let g4 = dir.file("Configurations/gpu.json", &g4_file());
    let app = TestApp::new("fan-import");
    // Read anew before each request: a busy computer needs longer for them all than a reading counts.
    let read = || {
        let mut signals = lock(&app.state.signals);
        signals.set("cpu.temp", 52.0);
        signals.set("gpu.hotspot", 61.0);
    };
    read();
    let folder = dir.0.display().to_string();
    let uri = format!("/api/fans/import?folder={}", query(&folder));
    read();
    let (status, _) = app.lan_call("GET", &uri, None).await;
    assert_eq!(status, FORBIDDEN, "from this PC only");
    let v = app.get(&uri).await;
    let files = v["files"].as_array().unwrap();
    assert_eq!(files.len(), 2, "{v:#}");
    let g1 = files.iter().find(|f| f["file"] == "userConfig.json").unwrap();
    assert_eq!((g1["program"].as_str(), g1["version"].as_u64()), (Some("fan_control"), Some(286)));
    let cpu = offer(g1, "curve:CPU radiator fans");
    assert_eq!(cpu["importable"], true);
    assert_eq!(cpu["outcome"]["type"], "curve");
    assert_eq!(cpu["sources"][0]["match"]["signal"], "cpu.temp");
    assert_eq!(cpu["sources"][0]["match"]["sure"], true);
    // The demo has no motherboard fans: the user picks the channel.
    assert_eq!(cpu["outputs"][0]["match"]["device"], Value::Null);
    assert!(v["stop_other"].as_str().unwrap().contains("stop the other program"));

    let before = std::fs::read(&path).unwrap();
    let when = std::fs::metadata(&path).unwrap().modified().unwrap();
    let body = |offer: &str, extra: Value| {
        let mut b = json!({"path": path.display().to_string(), "offer": offer, "folder": folder});
        b.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        b
    };
    read();
    let (status, _) = app.lan_call("POST", "/api/fans/import", Some(body("curve:CPU radiator fans", json!({})))).await;
    assert_eq!(status, FORBIDDEN);
    read();
    let (status, v) = app.send("POST", "/api/fans/import", body("curve:CPU radiator fans", json!({}))).await;
    assert_eq!(status, OK, "{v}");
    let c = &v["curve"];
    assert_eq!(c["name"], "CPU radiator fans");
    assert_eq!(c["points"], json!([[40.0, 25.0], [50.0, 32.0], [58.0, 42.0], [65.0, 55.0], [72.0, 72.0], [78.0, 90.0], [82.0, 100.0]]));
    assert_eq!((c["smooth"].as_bool(), c["hysteresis"].as_f64(), c["sensors"].clone()), (Some(false), Some(3.0), json!(["cpu.temp"])));
    assert_eq!(c["channels"], json!([]), "nothing applied: no channel follows it");
    assert!(v["stop_other"].is_string());
    read();
    let (status, v) = app.send("POST", "/api/fans/import", body("curve:CPU radiator fans", json!({"name": "CPU radiator fans"}))).await;
    assert_eq!((status, v["curve"]["name"].as_str()), (OK, Some("CPU radiator fans (2)")), "{v}");
    // Nothing on the channels; the other program's file as it was.
    let fans = app.get("/api/fans").await;
    assert!(fans["channels"].as_array().unwrap().iter().all(|c| c["config"]["mode"] == "unmanaged"));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), when);

    // G4's step curve: its error must be accepted; it needs a calculated sensor.
    let g4body = |extra: Value| {
        let mut b = json!({"path": g4.display().to_string(), "offer": "member:GPU Hotspot", "folder": folder});
        b.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        b
    };
    read();
    let (status, v) = app.send("POST", "/api/fans/import", g4body(json!({}))).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v.to_string().contains("accept"), "{v}");
    read();
    let (status, v) = app.send("POST", "/api/fans/import", g4body(json!({"accept_error": true}))).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["curve"]["points"].as_array().unwrap().len(), 8);
    let calc = lock(&app.state.config).calculated_sensors.clone();
    assert_eq!(calc.len(), 1);
    assert_eq!((calc[0].inputs.clone(), calc[0].window_s), (vec!["gpu.hotspot".to_string()], 3.0));
    assert_eq!(v["curve"]["sensors"], json!([calc[0].signal()]));

    // The mix itself isn't a curve; a fixed speed or a trigger aren't either.
    read();
    let (status, v) = app.send("POST", "/api/fans/import", g4body(json!({"offer": "curve:GPU"}))).await;
    assert_eq!(status, BAD, "{v}");
    // A sensor that must be picked: refused without a pick, and a pick must be a sensor Candela reads.
    let file = json!({"__VERSION__": "286", "FanControl": {"Controls": [{"Identifier": "Plugin/fan", "Enable": true, "SelectedFanCurve": {"Name": "Water"}}],
        "FanCurves": [{"Name": "Water", "Points": ["25,30", "40,100"], "SelectedTempSource": {"Identifier": "HWInfo/HWInfo/Loop/Water"}}]}});
    let water = dir.file("Configurations/water.json", file.to_string().as_bytes());
    let wbody = |extra: Value| {
        let mut b = json!({"path": water.display().to_string(), "offer": "curve:Water", "folder": folder});
        b.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        b
    };
    read();
    let (status, v) = app.send("POST", "/api/fans/import", wbody(json!({}))).await;
    assert!(status == BAD && v.to_string().contains("choose a Candela sensor"), "{status} {v}");
    read();
    let (status, v) = app.send("POST", "/api/fans/import", wbody(json!({"sensors": {"HWInfo/HWInfo/Loop/Water": "nope"}}))).await;
    assert_eq!(status, BAD, "{v}");
    read();
    let (status, v) = app.send("POST", "/api/fans/import", wbody(json!({"sensors": {"HWInfo/HWInfo/Loop/Water": "cpu.temp"}}))).await;
    assert_eq!((status, v["curve"]["sensors"].clone()), (OK, json!(["cpu.temp"])), "{v}");

    // A mix of the highest of five curves: all five, in one go. Its sensors that match
    // nothing are picked; without that nothing is made.
    let mix = |extra: Value| body("curve:Chassis airflow", extra);
    let picks = json!({"sensors": {"/memory/dimm/1/temperature/0": "cpu.temp", "/memory/dimm/3/temperature/0": "cpu.temp",
        "/lpc/nct6799d/temperature/22": "cpu.temp", "NVApiWrapper/0-GB202-A/sensor/0": "gpu.hotspot"}});
    let count = || lock(&app.state.config).fan_curves.len();
    let had = count();
    read();
    let (status, v) = app.send("POST", "/api/fans/import", mix(json!({}))).await;
    assert!(status == BAD && v.to_string().contains("choose a Candela sensor"), "{status} {v}");
    assert_eq!(count(), had);
    read();
    let (status, v) = app.send("POST", "/api/fans/import", mix(picks.clone())).await;
    assert_eq!(status, OK, "{v}");
    let names = |v: &Value| -> Vec<String> { v["curves"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap().to_string()).collect() };
    assert_eq!(names(&v), ["RAM 1", "RAM 3", "Board", "CPU", "GPU"]);
    assert_eq!((v["curve"]["name"].as_str(), v["curves"][4]["sensors"].clone()), (Some("RAM 1"), json!(["gpu.hotspot"])));
    assert_eq!(count(), had + 5);
    // Again, for another fan: the same curves, none made twice.
    let (status, again) = app.send("POST", "/api/fans/import", mix(picks)).await;
    assert_eq!((status, names(&again), count()), (OK, names(&v), had + 5), "{again}");

    // Only files the search finds; only offers the file has.
    read();
    let (status, _) = app.send("POST", "/api/fans/import", json!({"path": "/etc/passwd", "offer": "x"})).await;
    assert_eq!(status, NOT_FOUND);
    read();
    let (status, _) = app.send("POST", "/api/fans/import", body("curve:nope", json!({}))).await;
    assert_eq!(status, NOT_FOUND);
    assert_eq!(count(), 9);
}

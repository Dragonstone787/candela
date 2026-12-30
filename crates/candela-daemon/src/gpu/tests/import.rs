//! `GET` and `POST /api/gpu/import`: profiles listed by card, one added as a
//! preset, nothing written to the card or to the other program's file.

use super::*;
use crate::gpu::import::tests::{Dir, PLAIN, g3_card, g3_name, tweak_xml};

fn card() -> FakeGpu {
    let mut g = g3_card(GPU1);
    g.writes_need_admin = false;
    g
}

/// `s` for a query string.
fn query(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_found_slot_becomes_a_preset_without_touching_the_card() {
    let dir = Dir::new("api");
    let file = dir.file(&g3_name(10), PLAIN);
    let tweak_file = dir.file("10DE2204/User Mode.xml", &tweak_xml("ROG-STRIX-RTX3090-O24G"));
    let app = App::new("import", vec![card()], Config::default());
    let folder = dir.0.display().to_string();
    let uri = format!("/api/gpu/import?folder={}", query(&folder));
    let (status, _) = app.call("GET", &uri, None, true).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "from this PC only");
    let (status, v) = app.call("GET", &uri, None, false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let profiles = v["cards"][0]["profiles"].as_array().unwrap();
    assert_eq!(profiles.len(), 2, "{v:#}");
    let slot = profiles.iter().find(|p| p["program"] == "afterburner").unwrap();
    let path = slot["path"].as_str().unwrap().to_string();
    let before = std::fs::read(&file).unwrap();
    let body = |path: &str, set: &str| json!({"gpu": GPU1, "path": path, "set": set, "name": "Afterburner 1", "folder": folder});
    let (status, _) = app.call("POST", "/api/gpu/import", Some(body(&path, "Profile1")), true).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, v) = app.call("POST", "/api/gpu/import", Some(body(&path, "Profile1")), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["preset"]["name"], "Afterburner 1");
    assert_eq!(v["preset"]["values"]["core_offset_mhz"], -100.0);
    assert_eq!(v["preset"]["values"]["core_clock_max_mhz"], Value::Null);
    let saved = app.saved_config();
    let p = &saved.gpu.presets[GPU1][0];
    assert_eq!(p.values.core_clock_max_mhz, Some(candela_gpu::NO_LIMIT));
    assert_eq!(p.values.mem_offset_mhz, Some(1000.0));
    assert!(app.log.writes().is_empty(), "adding writes nothing to the card");
    // Somebody else's values, never on this card: no hotkey puts them there.
    assert_eq!(p.kept, Some(false));
    let refused = apply_known(&app.state, GPU1, &p.id);
    assert!(matches!(&refused, Err(crate::quick::Refused::Unavailable(why)) if why == refusals::NOT_BEFORE), "{refused:?}");
    assert!(app.log.writes().is_empty());
    assert_eq!(std::fs::read(&file).unwrap(), before, "nor to Afterburner's file");
    // An empty set, a set it doesn't import, GPU Tweak III's files, a file
    // the search doesn't find and another card's file are refused.
    let (status, v) = app.call("POST", "/api/gpu/import", Some(body(&path, "Startup")), false).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
    let (status, _) = app.call("POST", "/api/gpu/import", Some(body(&path, "Defaults")), false).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // GPU Tweak III: only the curve is imported, and it needs the card's
    // stock curve; the file stays as it was.
    let tweak = profiles.iter().find(|p| p["program"] == "gpu_tweak").unwrap();
    let tweak_before = std::fs::read(&tweak_file).unwrap();
    let (status, v) = app.call("POST", "/api/gpu/import", Some(body(tweak["path"].as_str().unwrap(), "0")), false).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("stock V/F curve"), "{v}");
    let (status, v) = app.call("POST", "/api/gpu/import", Some(body(tweak["path"].as_str().unwrap(), "Profile1")), false).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("isn't a profile"), "{v}");
    let (status, v) = app.call("POST", "/api/gpu/import", Some(body(tweak["path"].as_str().unwrap(), "3")), false).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("no profile 3"), "{v}");
    assert_eq!(std::fs::read(&tweak_file).unwrap(), tweak_before, "nor to GPU Tweak III's file");
    let (status, _) = app.call("POST", "/api/gpu/import", Some(body("/etc/passwd", "Profile1")), false).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "only files the search finds are read");
    let other = dir.file("VEN_10DE&DEV_2B85&SUBSYS_89E31043&REV_A1&BUS_10&DEV_0&FN_0.cfg", PLAIN);
    let (status, v) = app.call("POST", "/api/gpu/import", Some(body(&other.display().to_string(), "Profile1")), false).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("another card"), "{v}");
    assert_eq!(app.saved_config().gpu.presets[GPU1].len(), 1);
}

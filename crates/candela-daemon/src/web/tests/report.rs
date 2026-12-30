//! The problem report, for Settings → Expert.

use super::TestApp;
use crate::state::lock;
use axum::http::StatusCode;

#[tokio::test]
async fn the_report_has_every_section_and_nothing_private() {
    let app = TestApp::new("report");
    {
        let mut cfg = lock(&app.state.config);
        cfg.pairing_code = Some("WXYZ-7788".into());
        let id = app.state.devices.snapshot()[0].info.id.clone();
        cfg.devices.entry(id).or_default().name = Some("Annas Gehäuse".into());
    }
    let v = app.get("/api/report").await;
    let name = v["name"].as_str().unwrap();
    assert!(name.starts_with("candela-report-") && name.ends_with(".txt"), "{name}");
    let sections = v["sections"].as_array().unwrap();
    let ids: Vec<_> = sections.iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["versions", "modules", "devices", "settings", "log", "threads"]);
    for s in sections {
        let start = format!("== {} ==\n", s["title"].as_str().unwrap());
        assert!(s["text"].as_str().unwrap().starts_with(&start), "{s}");
    }
    let text = |id: &str| sections.iter().find(|s| s["id"] == id).unwrap()["text"].as_str().unwrap();
    assert!(text("versions").contains(concat!("Candela ", env!("CARGO_PKG_VERSION"), "\n")), "{}", text("versions"));
    // Every device by its driver's name, with its state.
    for d in app.state.devices.snapshot() {
        assert!(text("devices").contains(&format!("{}\n  id: ", d.info.name)), "{}: {}", d.info.name, text("devices"));
    }
    assert!(text("devices").contains("running, connected"), "{}", text("devices"));
    assert!(text("settings").contains("pairing_code: [set]\n"), "{}", text("settings"));
    assert!(text("threads").contains(" % of a core over "), "{}", text("threads"));
    let all = v.to_string();
    for private in ["WXYZ", "Annas"] {
        assert!(!all.contains(private), "{private}: {all}");
    }
}

#[tokio::test]
async fn only_this_pc_gets_the_report() {
    let app = TestApp::new("report-lan");
    let (status, v) = app.lan_call("GET", "/api/report", None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{v}");
}

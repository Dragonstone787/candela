//! Device capture over HTTP: the module gate and this-PC-only rule, a whole capture
//! with labelled steps (from a scripted backend: no USB device is touched), the
//! change list, exports, pcap imports, Candela's own recordings, a capture whose
//! transfers came without their data, and deleting; handing back for a capture and
//! taking back however it ends (stopped, by itself, the module removed, not
//! started), never what the user handed back, the confirmation for a fan, and the
//! notes on what Candela drove meanwhile.

use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::state::lock;
use crate::web::router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use candela_capture::backend::{Scripted, Stopped};
use candela_capture::devices::UsbDevice;
use candela_capture::event::{Phase, Status, Transfer, UsbEvent};
use candela_capture::format::{Capture, Collection, EtwEvent, EtwProvider, EtwSummary, Interface};
use candela_capture::recorder::{Recorder, RecordingIo, hid_device};
use candela_capture::{pcap, time, usb, usbpcap};
use candela_drivers::hid_util::{HidIo, MockIo};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tower::ServiceExt;

const BUSY: StatusCode = StatusCode::CONFLICT;
const HUB: &str = "0cf2:a102@001-4";
const KEYBOARD: &str = "046d:c31c@001-5";

fn install(app: &TestApp, on: bool) {
    crate::modules::set_installed(&mut lock(&app.state.config), crate::capture::MODULE_ID, on);
}

/// The UNI HUB SL-INF: a vendor-defined HID interface with numbered reports.
fn hub() -> UsbDevice {
    UsbDevice {
        id: HUB.into(),
        vid: 0x0cf2,
        pid: 0xa102,
        product: Some("UNI HUB".into()),
        bus: "001".into(),
        busnum: 1,
        address: 1,
        ports: vec![4],
        interfaces: vec![Interface {
            number: 0,
            class: 3,
            endpoints: vec![0x81, 0x01],
            collections: vec![Collection {
                page: 0xFF00,
                usage: 1,
                input_ids: vec![],
            }],
            report_ids: Some(true),
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// A boot keyboard.
fn keyboard() -> UsbDevice {
    UsbDevice {
        id: KEYBOARD.into(),
        vid: 0x046d,
        pid: 0xc31c,
        product: Some("Keyboard".into()),
        bus: "001".into(),
        busnum: 1,
        address: 2,
        ports: vec![5],
        interfaces: vec![Interface {
            number: 0,
            class: 3,
            subclass: 1,
            protocol: 1,
            endpoints: vec![0x81],
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn ev(
    address: u16,
    endpoint: u8,
    transfer: Transfer,
    phase: Phase,
    id: u64,
    setup: Option<[u8; 8]>,
    data: &[u8],
) -> UsbEvent {
    UsbEvent {
        ts_us: time::now_us(),
        bus: 1,
        address,
        endpoint,
        transfer,
        phase,
        id,
        status: Status::Ok,
        setup,
        data: data.to_vec(),
    }
}

/// A SET_REPORT feature report to the hub (the scripted backend puts it at address 1).
fn fan(id: u64, duty: u8) -> Vec<UsbEvent> {
    let setup = [0x21, 0x09, 0xE0, 0x03, 0x00, 0x00, 0x04, 0x00];
    vec![
        ev(
            1,
            0x00,
            Transfer::Control,
            Phase::Submit,
            id,
            Some(setup),
            &[0xE0, 0x20, 0x00, duty],
        ),
        ev(1, 0x00, Transfer::Control, Phase::Complete, id, None, &[]),
    ]
}

/// A keystroke from the keyboard (address 2).
fn keystroke(id: u64) -> Vec<UsbEvent> {
    vec![ev(
        2,
        0x81,
        Transfer::Interrupt,
        Phase::Complete,
        id,
        None,
        &[0, 0, 0x04, 0, 0, 0, 0, 0],
    )]
}

/// Waits until the running capture has taken `transfers` (kept or dropped).
async fn wait_for(app: &TestApp, transfers: u64) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let v = app.get("/api/capture/status").await;
        let live = &v["running"]["live"];
        let seen = live["packets"].as_u64().unwrap_or(0)
            + live["dropped"]["other_devices"].as_u64().unwrap_or(0);
        if seen >= transfers {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the capture never took {transfers} transfers: {v}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_capture_with_steps_from_start_to_export() {
    let app = TestApp::new("capture-flow");
    install(&app, true);
    let (backend, feed) = Scripted::fed(vec![hub(), keyboard()]);
    app.state.capture.set_backend(Arc::new(backend));

    let v = app.get("/api/capture/status").await;
    assert_eq!(
        (
            v["installed"].clone(),
            v["backend"]["ready"].clone(),
            v["running"].clone()
        ),
        (json!(true), json!(true), Value::Null)
    );
    let v = app.get("/api/capture/devices").await;
    let list = v["devices"].as_array().unwrap();
    let h = list.iter().find(|d| d["id"] == HUB).unwrap();
    assert_eq!(
        (h["known"].clone(), h["driver"].clone()),
        (json!(true), json!("lianli_uni_hub_slinf"))
    );
    assert_eq!(
        (h["private_input"].clone(), h["usage_pages"].clone()),
        (json!(false), json!(["ff00"]))
    );
    let k = list.iter().find(|d| d["id"] == KEYBOARD).unwrap();
    assert_eq!(k["private_input"], true);

    let (status, v) = app
        .send(
            "POST",
            "/api/capture/start",
            json!({ "devices": [HUB], "note": "L-Connect 3.1" }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["running"]["running"], true);
    let (status, _) = app
        .send("POST", "/api/capture/start", json!({ "devices": [HUB] }))
        .await;
    assert_eq!(status, BUSY, "one capture at a time");

    // Before the first step: the fan at 30 %.
    feed.send(fan(1, 30)).unwrap();
    wait_for(&app, 1).await;
    let (status, v) = app
        .send(
            "POST",
            "/api/capture/step",
            json!({ "label": "fan 1 → 50 %" }),
        )
        .await;
    assert_eq!((status, v["step"].clone()), (OK, json!(0)), "{v}");
    feed.send(fan(2, 50)).unwrap();
    feed.send(keystroke(3)).unwrap();
    wait_for(&app, 3).await;
    let (_, v) = app
        .send(
            "POST",
            "/api/capture/step",
            json!({ "label": "fan 1 → 100 %" }),
        )
        .await;
    assert_eq!(v["running"]["live"]["step"], "fan 1 → 100 %");
    feed.send(fan(4, 100)).unwrap();
    wait_for(&app, 4).await;
    let (status, _) = app
        .send("POST", "/api/capture/step", json!({ "end": true }))
        .await;
    assert_eq!(status, OK);
    let (status, _) = app
        .send("POST", "/api/capture/step", json!({ "label": "  " }))
        .await;
    assert_eq!(status, BAD, "a step needs a label");

    let (status, v) = app.call("POST", "/api/capture/stop", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    let s = &v["session"];
    assert_eq!(
        (s["packets"].clone(), s["steps"].clone()),
        (json!(3), json!(2))
    );
    assert_eq!(
        s["dropped"]["other_devices"], 1,
        "the keyboard's keystroke was dropped: {s}"
    );
    let id = s["id"].as_str().unwrap().to_string();
    let (status, _) = app.call("POST", "/api/capture/stop", None, &[]).await;
    assert_eq!(status, BUSY, "nothing runs any more");
    assert_eq!(
        app.get("/api/capture/status").await["last"]["id"],
        id.as_str()
    );

    // The change list says which byte the steps changed.
    let v = app
        .get(&format!("/api/capture/sessions/{id}?limit=10"))
        .await;
    let changes = v["changes"].as_array().unwrap();
    assert_eq!(
        changes[0]["changes"][0]["text"],
        "feature report E0, byte 3: 1E → 32 (30 → 50, as in the label)"
    );
    assert_eq!(
        changes[1]["changes"][0]["text"],
        "feature report E0, byte 3: 32 → 64 (50 → 100, as in the label)"
    );
    assert_eq!(v["packets_total"], 3);
    assert_eq!(v["packets"].as_array().unwrap().len(), 3);
    assert_eq!(v["capture"]["note"], "L-Connect 3.1");
    assert!(v["capture"].get("packets").is_none());
    assert_eq!(v["capture"]["devices"][0]["driver"], "lianli_uni_hub_slinf");
    let url = v["send"]["url"].as_str().unwrap();
    assert!(
        url.starts_with("https://github.com/") && url.contains("/issues/new?"),
        "{url}"
    );
    assert!(
        v["send"]["body"]
            .as_str()
            .unwrap()
            .contains("byte 3: 1E → 32")
    );
    // Without `limit`, no packets.
    assert!(
        app.get(&format!("/api/capture/sessions/{id}")).await["packets"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Exports.
    let file = download(&app, &format!("/api/capture/sessions/{id}/export")).await;
    let back = Capture::from_json(std::str::from_utf8(&file).unwrap()).unwrap();
    assert_eq!((back.id.as_str(), back.packets.len()), (id.as_str(), 3));
    let file = download(
        &app,
        &format!("/api/capture/sessions/{id}/export?format=pcapng"),
    )
    .await;
    assert_eq!(&file[..4], &[0x0A, 0x0D, 0x0D, 0x0A]);
    let file = download(
        &app,
        &format!("/api/capture/sessions/{id}/export?format=replay"),
    )
    .await;
    assert_eq!(
        String::from_utf8(file).unwrap().lines().next(),
        Some(r#"{"dir":"feature_out","data":"e020001e"}"#)
    );
    let (status, _) = app
        .call(
            "GET",
            &format!("/api/capture/sessions/{id}/export?format=zip"),
            None,
            &[],
        )
        .await;
    assert_eq!(status, BAD);

    // The list, and deleting.
    let v = app.get("/api/capture/sessions").await;
    assert_eq!(v["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(v["sessions"][0]["devices"][0]["vid"], "0cf2");
    let (status, _) = app
        .call("DELETE", &format!("/api/capture/sessions/{id}"), None, &[])
        .await;
    assert_eq!(status, OK);
    assert!(
        app.get("/api/capture/sessions").await["sessions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let (status, _) = app
        .call("GET", &format!("/api/capture/sessions/{id}"), None, &[])
        .await;
    assert_eq!(status, NOT_FOUND);
    let (status, _) = app
        .call("GET", "/api/capture/sessions/..%2F..%2Fconfig", None, &[])
        .await;
    assert!(status == BAD || status == NOT_FOUND, "{status}");
}

async fn download(app: &TestApp, uri: &str) -> Vec<u8> {
    let req = Request::builder()
        .uri(uri)
        .header("host", "127.0.0.1:7733")
        .body(Body::empty())
        .unwrap();
    let mut req = req;
    super::peer(&mut req, super::LOOPBACK);
    let resp = router(Arc::clone(&app.state)).oneshot(req).await.unwrap();
    assert_eq!(resp.status(), OK, "{uri}");
    assert!(
        resp.headers()["content-disposition"]
            .to_str()
            .unwrap()
            .starts_with("attachment; filename=")
    );
    axum::body::to_bytes(resp.into_body(), 1 << 24)
        .await
        .unwrap()
        .to_vec()
}

async fn upload(app: &TestApp, uri: &str, body: Vec<u8>) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("POST")
        .uri(uri)
        .header("host", "127.0.0.1:7733")
        .header("content-type", "application/octet-stream")
        .body(Body::from(body))
        .unwrap();
    let mut req = req;
    super::peer(&mut req, super::LOOPBACK);
    let resp = router(Arc::clone(&app.state)).oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn the_module_gate() {
    let app = TestApp::new("capture-gate");
    // The test configuration's modules were decided without it.
    let v = app.get("/api/capture/status").await;
    assert_eq!(v["installed"], false);
    for (method, uri) in [
        ("GET", "/api/capture/devices"),
        ("GET", "/api/capture/sessions"),
        ("POST", "/api/capture/stop"),
    ] {
        let (status, v) = app.call(method, uri, None, &[]).await;
        assert_eq!(status, NOT_FOUND, "{method} {uri}");
        assert!(
            v["error"].as_str().unwrap().contains("module is off"),
            "{v}"
        );
    }
    // With --no-hid (as the tests run) the real backend looks at no USB device.
    install(&app, true);
    let v = app.get("/api/capture/devices").await;
    assert_eq!(v["devices"], json!([]));
    assert!(v["problem"].as_str().unwrap().contains("--no-hid"), "{v}");
    assert!(
        app.get("/api/capture/status").await["backend"]["problem"]
            .as_str()
            .unwrap()
            .contains("--no-hid")
    );
}

#[tokio::test]
async fn removing_the_module_stops_a_running_capture() {
    let app = TestApp::new("capture-remove");
    install(&app, true);
    app.state
        .capture
        .set_backend(Arc::new(Scripted::new(vec![hub()], vec![fan(1, 30)])));
    let (status, v) = app
        .send("POST", "/api/capture/start", json!({ "devices": [HUB] }))
        .await;
    assert_eq!(status, OK, "{v}");
    install(&app, false);
    let v = app.get("/api/capture/status").await;
    assert_eq!(
        (v["installed"].clone(), v["running"].clone()),
        (json!(false), Value::Null)
    );
    let id = v["last"]["id"].as_str().unwrap();
    // It was saved.
    install(&app, true);
    let v = app
        .get(&format!("/api/capture/sessions/{id}?limit=5"))
        .await;
    assert_eq!(v["packets_total"], 1);
}

#[tokio::test]
async fn bad_requests() {
    let app = TestApp::new("capture-bad");
    install(&app, true);
    app.state
        .capture
        .set_backend(Arc::new(Scripted::new(vec![hub()], vec![])));
    let (status, _) = app
        .send("POST", "/api/capture/step", json!({ "label": "x" }))
        .await;
    assert_eq!(status, BUSY, "no capture runs");
    let (status, _) = app
        .send("POST", "/api/capture/start", json!({ "devices": [] }))
        .await;
    assert_eq!(status, BAD);
    let (status, _) = app
        .send(
            "POST",
            "/api/capture/start",
            json!({ "devices": ["1234:5678@001-9"] }),
        )
        .await;
    assert_eq!(status, NOT_FOUND);
    let (status, _) = app
        .send(
            "POST",
            "/api/capture/start",
            json!({ "devices": [HUB], "speed": 9 }),
        )
        .await;
    assert!(status.is_client_error());
}

#[tokio::test]
async fn other_computers_and_other_sites_are_refused() {
    let app = TestApp::new("capture-local");
    install(&app, true);
    let requests: [(&str, &str, Option<Value>); 6] = [
        ("GET", "/api/capture/status", None),
        ("GET", "/api/capture/devices", None),
        ("GET", "/api/capture/sessions", None),
        (
            "POST",
            "/api/capture/start",
            Some(json!({ "devices": [HUB] })),
        ),
        ("POST", "/api/capture/step", Some(json!({ "label": "x" }))),
        (
            "GET",
            "/api/capture/sessions/20261210-153012-0001/export",
            None,
        ),
    ];
    for (method, uri, body) in &requests {
        let mut req = Request::builder()
            .method(*method)
            .uri(*uri)
            .header("host", "192.168.1.20:7733")
            .header("content-type", "application/json")
            .body(
                body.as_ref()
                    .map_or_else(Body::empty, |b| Body::from(b.to_string())),
            )
            .unwrap();
        req.extensions_mut()
            .insert(axum::extract::ConnectInfo(std::net::SocketAddr::from((
                [192, 168, 1, 50],
                50_000,
            ))));
        crate::web::pairing::pair_for_test(&app.state, &mut req);
        let resp = router(Arc::clone(&app.state)).oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            FORBIDDEN,
            "{method} {uri} from another computer"
        );
    }
    let (status, _) = app
        .call(
            "POST",
            "/api/capture/start",
            Some(json!({ "devices": [HUB] })),
            &[("origin", "https://evil.example")],
        )
        .await;
    assert_eq!(status, FORBIDDEN, "from another site");
}

/// A USBPcap file: the hub's device, configuration and report descriptors, a
/// keyboard's, a feature report to the hub and a keystroke.
fn usbpcap_file() -> Vec<u8> {
    let t0 = 1_796_916_612_000_000;
    let mut b = pcap::write_header(usbpcap::LINKTYPE, 65_535);
    let mut irp = 0;
    let mut control =
        |b: &mut Vec<u8>, ts: i64, address: u16, setup: [u8; 8], out: &[u8], reply: &[u8]| {
            irp += 1;
            let head = usbpcap::Write {
                irp_id: irp,
                status: 0,
                function: usbpcap::URB_CONTROL_TRANSFER,
                completion: false,
                bus: 1,
                device: address,
                endpoint: setup[0] & 0x80,
                transfer: usbpcap::TRANSFER_CONTROL,
                stage: Some(usbpcap::STAGE_SETUP),
            };
            let mut payload = setup.to_vec();
            payload.extend_from_slice(out);
            pcap::write_record(b, ts, &usbpcap::write(&head, &payload));
            let tail = usbpcap::Write {
                completion: true,
                stage: Some(usbpcap::STAGE_COMPLETE),
                ..head
            };
            pcap::write_record(b, ts + 5, &usbpcap::write(&tail, reply));
        };
    let vendor_report: &[u8] = &[
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0xE0, 0x09, 0x01, 0xB1, 0x02, 0xC0,
    ];
    let hub_cfg = usb::make_configuration(&[(3, 0, 0, &[0x81, 0x01], vendor_report.len() as u16)]);
    let kb_cfg = usb::make_configuration(&[(3, 1, 1, &[0x81], 23)]);
    control(
        &mut b,
        t0,
        5,
        [0x80, 6, 0, 1, 0, 0, 18, 0],
        &[],
        &usb::make_device_descriptor(0x0cf2, 0xa102, 0),
    );
    control(
        &mut b,
        t0 + 10,
        5,
        [0x80, 6, 0, 2, 0, 0, hub_cfg.len() as u8, 0],
        &[],
        &hub_cfg,
    );
    control(
        &mut b,
        t0 + 20,
        5,
        [0x81, 6, 0, 0x22, 0, 0, vendor_report.len() as u8, 0],
        &[],
        vendor_report,
    );
    control(
        &mut b,
        t0 + 30,
        3,
        [0x80, 6, 0, 1, 0, 0, 18, 0],
        &[],
        &usb::make_device_descriptor(0x046d, 0xc31c, 0),
    );
    control(
        &mut b,
        t0 + 40,
        3,
        [0x80, 6, 0, 2, 0, 0, kb_cfg.len() as u8, 0],
        &[],
        &kb_cfg,
    );
    control(
        &mut b,
        t0 + 1_000,
        5,
        [0x21, 9, 0xE0, 3, 0, 0, 4, 0],
        &[0xE0, 0x20, 0x00, 0x32],
        &[],
    );
    let key = usbpcap::Write {
        irp_id: 99,
        status: 0,
        function: usbpcap::URB_BULK_OR_INTERRUPT_TRANSFER,
        completion: true,
        bus: 1,
        device: 3,
        endpoint: 0x81,
        transfer: usbpcap::TRANSFER_INTERRUPT,
        stage: None,
    };
    pcap::write_record(
        &mut b,
        t0 + 1_100,
        &usbpcap::write(&key, &[0, 0, 0x04, 0, 0, 0, 0, 0]),
    );
    b
}

#[tokio::test]
async fn wireshark_files_and_capture_documents_are_imported() {
    let app = TestApp::new("capture-import");
    install(&app, true);
    // Without devices: what is in the file.
    let (status, v) = upload(&app, "/api/capture/import", usbpcap_file()).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        (v["format"].clone(), v["linktypes"].clone()),
        (json!("pcap"), json!([249]))
    );
    let found = v["devices"].as_array().unwrap();
    let keys: Vec<&str> = found.iter().map(|d| d["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["1:3", "1:5"]);
    assert_eq!(found[0]["private_input"], true);
    assert_eq!(found[1]["vendor"], "Lian Li");
    assert!(
        app.get("/api/capture/sessions").await["sessions"]
            .as_array()
            .unwrap()
            .is_empty(),
        "nothing kept yet"
    );

    // With them: the hub is kept, the keyboard dropped.
    let (status, v) = upload(
        &app,
        "/api/capture/import?devices=1:5&note=from%20Wireshark",
        usbpcap_file(),
    )
    .await;
    assert_eq!(status, OK, "{v}");
    let id = v["session"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        (
            v["session"]["source"].clone(),
            v["session"]["packets"].clone()
        ),
        (json!("import"), json!(4))
    );
    let view = app.get(&format!("/api/capture/sessions/{id}")).await;
    assert_eq!(view["capture"]["note"], "from Wireshark");
    assert_eq!(view["changes"][0]["label"], "Whole capture");

    // A capture document someone sent: kept, under a new id if its own is taken.
    let doc = download(&app, &format!("/api/capture/sessions/{id}/export")).await;
    let (status, v) = upload(&app, "/api/capture/import", doc).await;
    assert_eq!(status, OK, "{v}");
    assert_ne!(v["session"]["id"], id.as_str());
    assert_eq!(
        app.get("/api/capture/sessions").await["sessions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    for bad in [
        b"hello".to_vec(),
        b"{\"format\":\"other\"}".to_vec(),
        pcap::write_header(1, 65_535),
    ] {
        let (status, v) = upload(&app, "/api/capture/import", bad).await;
        assert_eq!(status, BAD, "{v}");
    }
    let (status, v) = upload(&app, "/api/capture/import?devices=9:9", usbpcap_file()).await;
    assert_eq!(status, BAD, "{v}");
}

#[tokio::test]
async fn candelas_own_recordings_are_kept_with_the_others() {
    let app = TestApp::new("capture-recorder");
    install(&app, true);
    let rec = Recorder::new(time::session_id(time::now_us()), "Candela test");
    let dev = rec.add_device(hid_device(
        0x0cf2,
        0xa102,
        "UNI HUB SL-INF",
        "Lian Li",
        1,
        0xFF00,
        1,
    ));
    let mut io = RecordingIo::new(MockIo::new(), rec.clone(), dev);
    rec.step("fan 1 → 50 %").unwrap();
    io.send_feature_report(&[0xE0, 0x20, 0x00, 0x32]).unwrap();
    let id = crate::capture::store(&app.state, &rec.finish()).unwrap();
    let v = app.get(&format!("/api/capture/sessions/{id}")).await;
    assert_eq!(v["session"]["source"], "candela");
    assert_eq!(
        v["changes"][0]["changes"][0]["text"],
        "feature report E0: first sent, E0 20 00 32"
    );
    let lines = download(
        &app,
        &format!("/api/capture/sessions/{id}/export?format=replay"),
    )
    .await;
    assert_eq!(
        String::from_utf8(lines).unwrap(),
        "{\"dir\":\"feature_out\",\"data\":\"e0200032\"}\n"
    );
}

#[tokio::test]
async fn a_capture_whose_source_goes_away_saves_itself() {
    let app = TestApp::new("capture-gone");
    install(&app, true);
    let (backend, feed) = Scripted::fed(vec![hub()]);
    app.state.capture.set_backend(Arc::new(backend));
    let (status, v) = app
        .send("POST", "/api/capture/start", json!({ "devices": [HUB] }))
        .await;
    assert_eq!(status, OK, "{v}");
    feed.send(fan(1, 30)).unwrap();
    // The capture device stops delivering (unplugged controller, driver gone).
    drop(feed);
    let deadline = Instant::now() + Duration::from_secs(30);
    let v = loop {
        let v = app.get("/api/capture/status").await;
        if v["running"].is_null() {
            break v;
        }
        assert!(Instant::now() < deadline, "the capture never ended: {v}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    let id = v["last"]["id"].as_str().unwrap();
    assert!(v["last"]["error"].is_null(), "{v}");
    let view = app.get(&format!("/api/capture/sessions/{id}")).await;
    assert_eq!(view["session"]["packets"], 1);
    assert!(
        view["capture"]["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n.as_str().unwrap().contains("ended early")),
        "{view}"
    );
}

#[tokio::test]
async fn a_capture_whose_transfers_came_without_their_data_says_why() {
    let app = TestApp::new("capture-no-data");
    install(&app, true);
    let (mut backend, feed) = Scripted::fed(vec![hub()]);
    // What Windows' USB tracing reports when it logged the transfers, not their bytes.
    backend.stopped = Stopped {
        notes: vec!["a note from the source".into()],
        etw: Some(EtwSummary {
            providers: vec![EtwProvider {
                name: "Microsoft-Windows-USB-UCX".into(),
                keywords_first: "0x8001".into(),
                keywords: "0x8181".into(),
                keyword_names: ["Default", "PartialDataBusTrace", "FullDataBusTrace", "Rundown"]
                    .map(String::from)
                    .to_vec(),
                error: None,
            }],
            events: vec![EtwEvent {
                provider: "Microsoft-Windows-USB-UCX".into(),
                id: 21,
                what: "control transfer done".into(),
                count: 1003,
                without_data: 1003,
                layout: "tdh".into(),
                ..Default::default()
            }],
            transfers: 1003,
            without_data: 1003,
            ..Default::default()
        }),
    };
    app.state.capture.set_backend(Arc::new(backend));
    let (status, v) = app
        .send("POST", "/api/capture/start", json!({ "devices": [HUB] }))
        .await;
    assert_eq!(status, OK, "{v}");
    feed.send(fan(1, 30)).unwrap();
    wait_for(&app, 1).await;
    let (status, v) = app.call("POST", "/api/capture/stop", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    let problem = v["session"]["data_problem"].as_str().unwrap().to_string();
    assert!(
        problem.starts_with("None of the 1,003 transfers that moved data came with it")
            && problem.contains("Events that came: 21 (control transfer done) ×1,003.")
            && problem.contains("candela probe capture"),
        "{problem}"
    );
    let id = v["session"]["id"].as_str().unwrap().to_string();
    // Saved with the capture, shown with it, in the list and in the issue text.
    let view = app.get(&format!("/api/capture/sessions/{id}")).await;
    assert_eq!(view["capture"]["etw"]["without_data"], 1003);
    assert_eq!(view["capture"]["etw"]["providers"][0]["keywords"], "0x8181");
    assert_eq!(view["capture"]["notes"], json!(["a note from the source"]));
    assert_eq!(view["session"]["data_problem"], problem.as_str());
    let body = view["send"]["body"].as_str().unwrap();
    assert!(
        body.contains("**Windows' USB tracing**: keywords 0x8181 (Default, PartialDataBusTrace, FullDataBusTrace, Rundown)")
            && body.contains(&format!("**Transfer data**: {problem}")),
        "{body}"
    );
    let list = app.get("/api/capture/sessions").await;
    assert_eq!(list["sessions"][0]["data_problem"], problem.as_str());
    let file = download(&app, &format!("/api/capture/sessions/{id}/export")).await;
    let back = Capture::from_json(std::str::from_utf8(&file).unwrap()).unwrap();
    assert_eq!(back.etw.unwrap().events[0].count, 1003);
    // A capture with its data says nothing.
    let (backend, feed) = Scripted::fed(vec![hub()]);
    app.state.capture.set_backend(Arc::new(backend));
    let (status, v) = app
        .send("POST", "/api/capture/start", json!({ "devices": [HUB] }))
        .await;
    assert_eq!(status, OK, "{v}");
    feed.send(fan(2, 50)).unwrap();
    wait_for(&app, 1).await;
    let (_, v) = app.call("POST", "/api/capture/stop", None, &[]).await;
    assert!(v["session"].get("data_problem").is_none(), "{v}");
    assert!(v["session"]["id"].is_string());
}

/// A device Candela drives on the hub's USB device (its id names the hub's).
const DRIVEN: &str = "lianli_uni_hub_slinf:0cf2:a102:test";

/// The capture app with the hub and the keyboard, and a device of Candela's
/// driving the hub, which runs.
async fn driven_hub(name: &str) -> (TestApp, crate::devices::testing::SharedLog) {
    let app = TestApp::new(name);
    install(&app, true);
    app.state
        .capture
        .set_backend(Arc::new(Scripted::new(vec![hub(), keyboard()], vec![])));
    let (dev, log) = crate::devices::testing::Flaky::new(DRIVEN);
    app.state
        .devices
        .adopt(Box::new(dev), &crate::config::DeviceSettings::default());
    app.wait_state(DRIVEN, "running").await;
    (app, log)
}

async fn row(app: &TestApp, id: &str) -> Value {
    let v = app.get("/api/capture/devices").await;
    v["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == id)
        .cloned()
        .unwrap()
}

#[tokio::test]
async fn a_capture_hands_back_what_candela_drives_and_takes_it_back_when_it_stops() {
    let (app, log) = driven_hub("capture-handback").await;
    let h = row(&app, HUB).await;
    assert_eq!(
        (h["candela_uses"].clone(), h["handed_back"].clone()),
        (json!(true), json!(false))
    );
    assert_eq!(h["candela"][0]["id"], DRIVEN);
    let k = row(&app, KEYBOARD).await;
    assert_eq!(
        (k["candela"].clone(), k["candela_uses"].clone()),
        (json!([]), json!(false))
    );

    // Started with "hand it back first": Candela lets go before the capture runs.
    let (status, v) = app
        .send(
            "POST",
            "/api/capture/start",
            json!({ "devices": [HUB], "hand_back": true }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["running"]["handed_back"][0]["id"], DRIVEN);
    assert_eq!(log.lock().unwrap().stops, 1, "stopped");
    assert_eq!(Arc::strong_count(&log), 1, "and closed");
    let h = row(&app, HUB).await;
    assert_eq!(
        (h["candela_uses"].clone(), h["handed_back"].clone()),
        (json!(false), json!(true))
    );
    assert_eq!(
        (
            h["candela"][0]["handed_back"].clone(),
            h["candela"][0]["by"].clone()
        ),
        (json!(true), json!("capture"))
    );

    // Stopped: taken back (a user's rescan opens it again, as if just found).
    let (status, v) = app.call("POST", "/api/capture/stop", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["taken_back"][0]["id"], DRIVEN);
    assert!(app.state.hand_back.units().is_empty());
    // The saved capture says it was handed back.
    let id = v["session"]["id"].as_str().unwrap();
    let saved = app.get(&format!("/api/capture/sessions/{id}")).await;
    let notes = saved["capture"]["notes"].to_string();
    assert!(
        notes.contains("Handed back by Candela for this capture, so only the maker's app drove it"),
        "{notes}"
    );
}

#[tokio::test]
async fn unticking_take_back_leaves_it_handed_back() {
    let (app, _log) = driven_hub("capture-keep").await;
    // Handed back on the capture page before the capture.
    let (status, v) = app
        .send(
            "POST",
            "/api/capture/hand_back",
            json!({ "devices": [HUB] }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["handed_back"][0]["id"], DRIVEN);
    let (status, v) = app
        .send("POST", "/api/capture/start", json!({ "devices": [HUB] }))
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        v["running"]["handed_back"][0]["id"], DRIVEN,
        "the capture takes it back when it stops"
    );
    let (status, v) = app
        .send("POST", "/api/capture/stop", json!({ "take_back": false }))
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["taken_back"], json!([]));
    let d = app.device(DRIVEN).await;
    assert_eq!(
        (
            d["handed_back"]["by"].clone(),
            d["status"]["health"].clone()
        ),
        (json!("capture"), json!("off"))
    );
    // Taken back on the capture page.
    let (status, v) = app
        .send(
            "POST",
            "/api/capture/take_back",
            json!({ "devices": [HUB] }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["taken_back"][0]["id"], DRIVEN);
    assert!(app.state.hand_back.units().is_empty());
}

/// Another device of Candela's on the hub's USB device.
const SECOND: &str = "lianli_uni_hub_slinf:0cf2:a102:second";

/// Waits until the capture status passes `ok`, and returns it.
async fn status_until(app: &TestApp, ok: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let v = app.get("/api/capture/status").await;
        if ok(&v) {
            return v;
        }
        assert!(
            Instant::now() < deadline,
            "the capture status never got there: {v}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn start_handing_back(app: &TestApp) -> Value {
    let (status, v) = app
        .send(
            "POST",
            "/api/capture/start",
            json!({ "devices": [HUB], "hand_back": true }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    v
}

#[tokio::test]
async fn a_capture_that_ends_by_itself_takes_back_what_was_handed_back_for_it() {
    let (app, _log) = driven_hub("capture-ends").await;
    let (backend, feed) = Scripted::fed(vec![hub(), keyboard()]);
    app.state.capture.set_backend(Arc::new(backend));
    let v = start_handing_back(&app).await;
    assert_eq!(
        (
            v["running"]["handed_back"][0]["id"].clone(),
            v["running"]["take_back"].clone()
        ),
        (json!(DRIVEN), json!(true))
    );
    // The capture device goes away: the capture ends by itself and takes back.
    drop(feed);
    let v = status_until(&app, |v| {
        v["running"].is_null() && !v["last"]["taken_back"].is_null()
    })
    .await;
    assert_eq!(
        (
            v["last"]["by_itself"].clone(),
            v["last"]["taking_back"].clone(),
            v["last"]["taken_back"][0]["id"].clone()
        ),
        (json!(true), json!(false), json!(DRIVEN))
    );
    assert!(app.state.hand_back.units().is_empty());
    let id = v["last"]["id"].as_str().unwrap().to_string();
    // A Stop pressed just then answers for it, once.
    let (status, v) = app.call("POST", "/api/capture/stop", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(
        (v["session"]["id"].clone(), v["taken_back"][0]["id"].clone()),
        (json!(id), json!(DRIVEN))
    );
    let (status, _) = app.call("POST", "/api/capture/stop", None, &[]).await;
    assert_eq!(status, BUSY, "answered already");
}

#[tokio::test]
async fn unticked_while_it_runs_a_capture_ending_by_itself_leaves_it_handed_back() {
    let (app, _log) = driven_hub("capture-ends-kept").await;
    let (backend, feed) = Scripted::fed(vec![hub(), keyboard()]);
    app.state.capture.set_backend(Arc::new(backend));
    start_handing_back(&app).await;
    let (status, v) = app
        .send(
            "POST",
            "/api/capture/take_back_after",
            json!({ "take_back": false }),
        )
        .await;
    assert_eq!(
        (status, v["running"]["take_back"].clone()),
        (OK, json!(false)),
        "{v}"
    );
    drop(feed);
    let v = status_until(&app, |v| v["running"].is_null()).await;
    assert_eq!(
        (
            v["last"]["taken_back"].clone(),
            v["last"]["taking_back"].clone()
        ),
        (Value::Null, json!(false)),
        "{v}"
    );
    assert_eq!(app.device(DRIVEN).await["handed_back"]["by"], "capture");
    // The Stop that comes then says what to do: here, keep it handed back.
    let (status, v) = app
        .send("POST", "/api/capture/stop", json!({ "take_back": false }))
        .await;
    assert_eq!((status, v["taken_back"].clone()), (OK, json!([])), "{v}");
    assert_eq!(app.state.hand_back.units().len(), 1);
    // No capture runs: there is nothing to untick.
    let (status, _) = app
        .send(
            "POST",
            "/api/capture/take_back_after",
            json!({ "take_back": true }),
        )
        .await;
    assert_eq!(status, BUSY);
}

#[tokio::test]
async fn removing_the_module_takes_back_what_was_handed_back_for_the_capture() {
    let (app, _log) = driven_hub("capture-remove-back").await;
    start_handing_back(&app).await;
    install(&app, false);
    let v = status_until(&app, |v| {
        v["running"].is_null() && !v["last"]["taken_back"].is_null()
    })
    .await;
    assert_eq!(v["last"]["taken_back"][0]["id"], DRIVEN, "{v}");
    assert!(app.state.hand_back.units().is_empty());
}

#[tokio::test]
async fn a_capture_that_doesnt_start_takes_back_only_what_it_handed_back() {
    let (app, _log) = driven_hub("capture-no-start").await;
    // Handed back on the capture page, for the next capture.
    let (status, v) = app
        .send(
            "POST",
            "/api/capture/hand_back",
            json!({ "devices": [HUB] }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    // Another device of Candela's on the hub, found since.
    let (dev, _second) = crate::devices::testing::Flaky::new(SECOND);
    app.state
        .devices
        .adopt(Box::new(dev), &crate::config::DeviceSettings::default());
    app.wait_state(SECOND, "running").await;
    // A backend that can't capture the hub.
    let mut backend = Scripted::new(vec![hub(), keyboard()], vec![]);
    backend.places.clear();
    app.state.capture.set_backend(Arc::new(backend));
    let (status, v) = app
        .send(
            "POST",
            "/api/capture/start",
            json!({ "devices": [HUB], "hand_back": true }),
        )
        .await;
    assert_eq!(status, BAD, "{v}");
    // What the start handed back is taken back; what the capture page handed back
    // for the next capture stays.
    let units = app.state.hand_back.units();
    assert_eq!(units.len(), 1, "{units:?}");
    assert!(units[0].has(crate::handback::Kind::Device, DRIVEN));
    assert!(!units[0].has(crate::handback::Kind::Device, SECOND));
    assert!(app.get("/api/capture/status").await["running"].is_null());
}

#[tokio::test]
async fn a_capture_never_takes_back_what_the_user_handed_back() {
    let (app, _log) = driven_hub("capture-users").await;
    let v = start_handing_back(&app).await;
    assert_eq!(v["running"]["handed_back"][0]["id"], DRIVEN);
    // The user hands it back on the Devices page meanwhile: now it is theirs.
    let uri = format!("/api/devices/{}/hand_back", DRIVEN.replace(':', "%3A"));
    let (status, v) = app.call("POST", &uri, None, &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["handed_back"]["by"], "user");
    assert_eq!(
        app.get("/api/capture/status").await["running"]["handed_back"],
        json!([])
    );
    let (status, v) = app.call("POST", "/api/capture/stop", None, &[]).await;
    assert_eq!((status, v["taken_back"].clone()), (OK, json!([])), "{v}");
    assert_eq!(app.device(DRIVEN).await["handed_back"]["by"], "user");
}

#[tokio::test]
async fn a_capture_asks_before_a_fan_stays_at_one_speed() {
    let app = TestApp::new("capture-confirm");
    install(&app, true);
    app.state
        .capture
        .set_backend(Arc::new(Scripted::new(vec![hub(), keyboard()], vec![])));
    let (dev, log) = crate::devices::testing::Flaky::new(DRIVEN);
    log.lock().unwrap().held_pump = true;
    app.state
        .devices
        .adopt(Box::new(dev), &crate::config::DeviceSettings::default());
    app.wait_state(DRIVEN, "running").await;
    for (uri, body) in [
        (
            "/api/capture/start",
            json!({ "devices": [HUB], "hand_back": true }),
        ),
        ("/api/capture/hand_back", json!({ "devices": [HUB] })),
    ] {
        let (status, v) = app.send("POST", uri, body).await;
        assert_eq!(
            (
                status,
                v["needs_confirm"].clone(),
                v["fans"][0]["can_hand_back"].clone()
            ),
            (BUSY, json!(true), json!(false)),
            "{uri}: {v}"
        );
        assert!(app.state.hand_back.units().is_empty(), "{uri}");
    }
    assert!(app.get("/api/capture/status").await["running"].is_null());
    let (status, v) = app
        .send(
            "POST",
            "/api/capture/start",
            json!({ "devices": [HUB], "hand_back": true, "confirm": true }),
        )
        .await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["running"]["handed_back"][0]["id"], DRIVEN);
}

#[tokio::test]
async fn the_notes_say_what_candela_drove_while_the_capture_ran() {
    let (app, _log) = driven_hub("capture-notes").await;
    // Driven the whole time.
    let (status, v) = app
        .send("POST", "/api/capture/start", json!({ "devices": [HUB] }))
        .await;
    assert_eq!(status, OK, "{v}");
    let (_, v) = app.call("POST", "/api/capture/stop", None, &[]).await;
    let id = v["session"]["id"].as_str().unwrap().to_string();
    let notes =
        app.get(&format!("/api/capture/sessions/{id}")).await["capture"]["notes"].to_string();
    assert!(
        notes.contains("Candela drove this during the capture too, so some packets may be its own: UNI HUB SL-INF"),
        "{notes}"
    );
    // Handed back partway through.
    let (status, v) = app
        .send("POST", "/api/capture/start", json!({ "devices": [HUB] }))
        .await;
    assert_eq!(status, OK, "{v}");
    let uri = format!("/api/devices/{}/hand_back", DRIVEN.replace(':', "%3A"));
    let (status, v) = app.call("POST", &uri, None, &[]).await;
    assert_eq!(status, OK, "{v}");
    let (_, v) = app.call("POST", "/api/capture/stop", None, &[]).await;
    let id = v["session"]["id"].as_str().unwrap().to_string();
    let notes =
        app.get(&format!("/api/capture/sessions/{id}")).await["capture"]["notes"].to_string();
    assert!(
        notes.contains("Candela drove this for part of the capture, so some packets may be its own: UNI HUB SL-INF")
            && !notes.contains("only the maker's app drove it"),
        "{notes}"
    );
}

/// A gaming keyboard's answers on its maker's channel keep only their length,
/// unless the start asks to keep them.
#[tokio::test]
async fn a_keyboards_answers_keep_only_their_length_unless_kept() {
    let mut kb = keyboard();
    kb.interfaces.push(Interface { number: 1, class: 0xFF, endpoints: vec![0x82], ..Default::default() });
    for keep in [false, true] {
        let app = TestApp::new(if keep { "capture-keys-kept" } else { "capture-keys" });
        install(&app, true);
        let (backend, feed) = Scripted::fed(vec![kb.clone()]);
        app.state.capture.set_backend(Arc::new(backend));
        assert_eq!(app.get("/api/capture/devices").await["devices"][0]["keyboard"], true);
        let body = json!({ "devices": [KEYBOARD], "keep_keyboard_answers": keep });
        assert_eq!(app.send("POST", "/api/capture/start", body).await.0, OK);
        feed.send(vec![ev(1, 0x82, Transfer::Interrupt, Phase::Complete, 1, None, &[0x11, 0x04, 0x00])]).unwrap();
        wait_for(&app, 1).await;
        let (status, v) = app.call("POST", "/api/capture/stop", None, &[]).await;
        assert_eq!(status, OK, "{v}");
        let id = v["session"]["id"].as_str().unwrap().to_string();
        let c = app.get(&format!("/api/capture/sessions/{id}/export")).await;
        assert_eq!(c["packets"][0]["data"], if keep { "110400" } else { "000000" }, "{c}");
    }
}

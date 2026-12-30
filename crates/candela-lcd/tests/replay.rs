//! Regression traces: two screen drivers run a fixed session against a recorded
//! trace (`tests/traces/*.jsonl`) and must write exactly the recorded reports.
//!
//! The traces were recorded from the scripted devices below, the way the drivers'
//! unit tests script them, so any change to what the drivers send shows here. After
//! a deliberate protocol change, record them again and review the diff:
//!
//! ```text
//! CANDELA_BLESS_TRACES=1 cargo test -p candela-lcd --test replay
//! ```
//!
//! Recording a trace on real hardware: `crates/candela-drivers/tests/README.md`.
//! Live frames are left out: their JPEG bytes come from the encoder, whose SIMD
//! path is chosen per CPU, and the unit tests cover how frames are cut into reports.

use candela_lcd::drivers::asus_rog_lcd::AsusRogLcd;
use candela_lcd::drivers::lianli_hid_lcd::LianLiHidLcd;
use candela_lcd::transport::BulkIo;
use candela_lcd::transport::mock::{Event, MockBus, Reply};
use candela_lcd::transport::replay::{Replay, parse_trace, record, trace_lines};
use candela_lcd::{HwSlot, LcdDevice, LcdInfo, LcdMode, LcdShape};
use std::path::PathBuf;
use std::time::Duration;

/// Set to record the traces again from the scripted devices.
const BLESS: &str = "CANDELA_BLESS_TRACES";

fn trace_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/traces")
        .join(format!("{name}.jsonl"))
}

/// Replays trace `name` while `session` drives the device; with [`BLESS`] set,
/// first records it from `scripted`, the device as the unit tests script it.
fn check(name: &str, scripted: fn(&MockBus), session: fn(&MockBus)) {
    let path = trace_path(name);
    if std::env::var_os(BLESS).is_some() {
        let bus = MockBus::new();
        scripted(&bus);
        session(&bus);
        std::fs::write(&path, trace_lines(&record(&bus.events()))).unwrap();
    }
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (record it with {BLESS}=1)", path.display()));
    let steps = parse_trace(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(
        steps.iter().any(|s| s.dir.from_host()),
        "{name}: an empty trace checks nothing"
    );
    let bus = MockBus::new();
    let replay = Replay::attach(&bus, steps);
    session(&bus);
    if let Err(e) = replay.finish() {
        panic!(
            "{name}: the driver no longer sends what {} recorded: {e}\nIf the change is deliberate, \
             record the trace again: {BLESS}=1 cargo test -p candela-lcd --test replay",
            path.display()
        );
    }
}

fn info(driver: &str, name: &str, vendor: &str, width: u32, height: u32) -> LcdInfo {
    // A new panel id for every session: drivers remember per panel what they sent
    // in this run (the ASUS panel's brightness report), and tests share one run.
    static SESSIONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = SESSIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    LcdInfo {
        id: format!("{driver}:replay-{n}"),
        name: name.into(),
        vendor: vendor.into(),
        driver: driver.into(),
        location: "replay".into(),
        serial: None,
        firmware: None,
        width,
        height,
        shape: LcdShape::Rectangle,
    }
}

/// A Lian Li HydroShift LCD as the driver's unit tests script it: firmware version
/// and date, a status reply to each handshake, and an acknowledgement of each LCD
/// settings command; silence otherwise.
fn scripted_aio(bus: &MockBus) {
    bus.respond(|e| match e {
        Event::HidWrite(p) if p[..2] == [0x01, 0x86] => vec![
            Reply::Hid(vec![0x01, 0x86, 0, 0, 0, 3, b'1', b'.', b'6']),
            Reply::Hid(vec![0x01, 0x86, 0, 0, 0, 4, b'2', b'0', b'2', b'5']),
        ],
        // Fan 600 rpm, pump 2400 rpm, coolant 37.5 °C.
        Event::HidWrite(p) if p[..2] == [0x01, 0x81] => {
            vec![Reply::Hid(vec![
                0x01, 0x81, 0, 0, 0, 7, 0x02, 0x58, 0x09, 0x60, 1, 37, 5,
            ])]
        }
        Event::HidWrite(p) if p[..2] == [0x02, 0x0C] => vec![Reply::Hid(vec![0x02, 0x0C])],
        _ => vec![],
    });
}

/// Start (settle, firmware, handshake, LCD settings), a rotation, screen off and on
/// again, a brightness change, a keepalive two seconds later (status query and LCD
/// health check), and stop (back to the AIO's own screen).
fn hydroshift_session(bus: &MockBus) {
    let info = info("lianli_hid_lcd", "HydroShift LCD", "Lian Li", 480, 480);
    let mut lcd = LianLiHidLcd::new(info, Box::new(bus.hid()), bus.clock());
    lcd.start().unwrap();
    assert_eq!(lcd.info().firmware.as_deref(), Some("1.6"));
    lcd.set_option("rotation", &serde_json::json!("90"))
        .unwrap();
    lcd.set_mode(&LcdMode::Off).unwrap();
    lcd.set_mode(&LcdMode::Live).unwrap();
    lcd.set_brightness(80).unwrap();
    bus.clock().sleep(Duration::from_secs(2));
    lcd.keepalive().unwrap();
    lcd.stop().unwrap();
}

/// The ASUS ROG panel as its unit tests script it: a stale input report waits when
/// the driver starts, and it is silent otherwise.
fn scripted_panel(bus: &MockBus) {
    bus.push_hid(vec![0xEE, 0x99]);
}

/// Start (drain, sync), the dual hardware-monitor layout with two slots, a
/// brightness change, one slot changed a second later and sent by keepalive, and
/// stop (back to the first built-in wallpaper).
fn asus_session(bus: &MockBus) {
    let info = info(
        "asus_rog_lcd",
        "ROG Crosshair X870E Extreme LCD",
        "ASUS",
        720,
        1280,
    );
    let b = bus.clone();
    let mut lcd = AsusRogLcd::new(
        info,
        Box::new(bus.hid()),
        Box::new(move || Ok(Box::new(b.bulk()) as Box<dyn BulkIo>)),
        bus.clock(),
    );
    lcd.start().unwrap();
    lcd.set_mode(&LcdMode::HardwareMonitor {
        layout: "dual".into(),
        theme: 2,
    })
    .unwrap();
    lcd.set_hw_monitor_slots(&[HwSlot::new("CPU", "45 °C"), HwSlot::new("GPU", "61 °C")])
        .unwrap();
    lcd.set_brightness(70).unwrap();
    bus.clock().sleep(Duration::from_secs(1));
    lcd.set_hw_monitor_slots(&[HwSlot::new("CPU", "46 °C"), HwSlot::new("GPU", "61 °C")])
        .unwrap();
    lcd.keepalive().unwrap();
    lcd.stop().unwrap();
    assert!(
        bus.bulk_writes().is_empty(),
        "only flash uploads use the bulk interface"
    );
}

#[test]
fn lianli_hydroshift_lcd_sends_the_recorded_reports() {
    check("lianli_hid_lcd", scripted_aio, hydroshift_session);
}

#[test]
fn asus_rog_lcd_sends_the_recorded_reports() {
    check("asus_rog_lcd", scripted_panel, asus_session);
}

/// The check itself: a trace with one report changed must fail, naming the step.
#[test]
fn a_changed_report_is_caught() {
    let bus = MockBus::new();
    scripted_panel(&bus);
    asus_session(&bus);
    let mut steps = record(&bus.events());
    let last = steps.iter().rposition(|s| s.dir.from_host()).unwrap();
    steps[last].data[1] ^= 0xFF;
    let bus = MockBus::new();
    let replay = Replay::attach(&bus, steps);
    asus_session(&bus);
    let e = replay.finish().unwrap_err();
    assert!(
        e.contains(&format!("step {}", last + 1)) && e.contains("byte 1"),
        "{e}"
    );
}

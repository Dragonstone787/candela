//! The replay harness: recorded HID traces (`tests/traces/*.jsonl`, JSON lines
//! `{"dir":"out"|"in"|"feature_out"|"feature_in","data":"<hex>"}`) played back by
//! `hid_util::ReplayIo`, which answers with the recorded responses and checks that
//! the code under test sends exactly the recorded reports. See `README.md` here for
//! recording traces on real hardware.
//!
//! The drivers in this crate build their devices only from an opened hidapi
//! interface, so the regression traces of real drivers live with the screen
//! drivers, which take any transport (`crates/candela-lcd/tests/replay.rs`), or
//! are replayed by a driver's own unit tests (`msi_laptop_keyboard-*.jsonl`). These
//! tests pin down the harness itself, with `traces/example.jsonl`, a hand-written
//! trace (not a recording) of the small exchange in [`session`].

use candela_core::DeviceError;
use candela_drivers::hid_util::{HidIo, ReplayIo, TraceDir, TraceStep, parse_trace, trace_lines};
use std::path::PathBuf;

fn traces() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/traces")
}

fn example() -> Vec<TraceStep> {
    parse_trace(&std::fs::read_to_string(traces().join("example.jsonl")).unwrap()).unwrap()
}

/// What `example.jsonl` records: the device announces itself (input report 3),
/// answers a version request (`00 01`) with input report 1, then the host sets and
/// reads back feature report 7, and says goodbye (`00 02`). Returns the version.
fn session(io: &mut impl HidIo) -> Result<u16, DeviceError> {
    let mut buf = [0u8; 64];
    let n = io.read_timeout(&mut buf, 100)?;
    assert_eq!(
        &buf[..n],
        &[0x03, 0x00],
        "the announcement waits from the start"
    );
    io.write(&[0x00, 0x01])?;
    let n = io.read_timeout(&mut buf, 100)?;
    let version = u16::from_be_bytes([buf[1], buf[2]]);
    assert_eq!(n, 3);
    // Silence once the recorded replies are read.
    assert!(matches!(
        io.read_timeout(&mut buf, 100),
        Err(DeviceError::Timeout)
    ));
    io.send_feature_report(&[0x07, 0x02, 0xFF])?;
    buf[0] = 0x07;
    let n = io.get_feature_report(&mut buf)?;
    assert_eq!(&buf[..n], &[0x07, 0x02, 0xFF, 0x00]);
    io.write(&[0x00, 0x02])?;
    Ok(version)
}

#[test]
fn every_trace_file_is_well_formed() {
    let mut seen = 0;
    for entry in std::fs::read_dir(traces()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let steps = parse_trace(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(
            steps.iter().any(|s| s.dir.from_host()),
            "{}: no host report to check",
            path.display()
        );
        // Kept in the form the tools write, so diffs of re-recorded traces stay small.
        assert_eq!(
            trace_lines(&steps),
            text,
            "{}: not in canonical form",
            path.display()
        );
        seen += 1;
    }
    assert!(seen > 0);
}

#[test]
fn a_replay_answers_in_recorded_order() {
    let replay = ReplayIo::new(example());
    let mut device = replay.clone();
    assert_eq!(session(&mut device).unwrap(), 0x000C);
    replay.finish().unwrap();
}

#[test]
fn input_reports_on_request_come_from_the_recorded_inputs() {
    let replay = ReplayIo::new(vec![
        TraceStep::new(TraceDir::Out, vec![0x00, 0x10]),
        TraceStep::new(TraceDir::In, vec![0x05, 0x42]),
    ]);
    let mut device = replay.clone();
    let mut buf = [0x05, 0, 0];
    assert!(
        matches!(device.get_input_report(&mut buf), Err(DeviceError::Timeout)),
        "not before the request"
    );
    device.write(&[0x00, 0x10]).unwrap();
    assert_eq!(device.get_input_report(&mut buf).unwrap(), 2);
    assert_eq!(buf[..2], [0x05, 0x42]);
    replay.finish().unwrap();
}

#[test]
fn a_changed_report_is_named_and_stops_the_replay() {
    let replay = ReplayIo::new(example());
    let mut device = replay.clone();
    let mut buf = [0u8; 8];
    device.read_timeout(&mut buf, 10).unwrap();
    let e = device.write(&[0x00, 0x09]).unwrap_err();
    assert!(matches!(e, DeviceError::Protocol(_)));
    // Everything after a difference fails too, and `finish` names the first one.
    assert!(device.write(&[0x00, 0x01]).is_err());
    let e = replay.finish().unwrap_err();
    assert!(
        e.contains("step 2") && e.contains("0001") && e.contains("0009") && e.contains("byte 1"),
        "{e}"
    );
}

#[test]
fn the_kind_of_report_counts() {
    let replay = ReplayIo::new(vec![TraceStep::new(TraceDir::FeatureOut, vec![0x07, 0x01])]);
    let mut device = replay.clone();
    assert!(device.write(&[0x07, 0x01]).is_err());
    let e = replay.finish().unwrap_err();
    assert!(
        e.contains("feature_out 0701") && e.contains("out 0701"),
        "{e}"
    );
}

#[test]
fn missing_and_extra_reports_are_caught() {
    let replay = ReplayIo::new(example());
    let mut device = replay.clone();
    let mut buf = [0u8; 8];
    device.read_timeout(&mut buf, 10).unwrap();
    device.write(&[0x00, 0x01]).unwrap();
    let e = replay.finish().unwrap_err();
    assert!(
        e.contains("stopped early")
            && e.contains("2 recorded host reports")
            && e.contains("step 4"),
        "{e}"
    );

    let replay = ReplayIo::new(vec![TraceStep::new(TraceDir::Out, vec![0x00, 0x01])]);
    let mut device = replay.clone();
    device.write(&[0x00, 0x01]).unwrap();
    assert!(device.write(&[0x00, 0x02]).is_err());
    let e = replay.finish().unwrap_err();
    assert!(e.contains("after the last recorded step"), "{e}");
}

#[test]
fn feature_reads_must_ask_for_the_recorded_report() {
    let replay = ReplayIo::new(vec![
        TraceStep::new(TraceDir::FeatureOut, vec![0x07, 0x02]),
        TraceStep::new(TraceDir::FeatureIn, vec![0x07, 0x02, 0x01]),
    ]);
    let mut device = replay.clone();
    device.send_feature_report(&[0x07, 0x02]).unwrap();
    let mut buf = [0x08, 0, 0];
    assert!(matches!(
        device.get_feature_report(&mut buf),
        Err(DeviceError::Protocol(_))
    ));
    let e = replay.finish().unwrap_err();
    assert!(e.contains("feature report 08") && e.contains("07"), "{e}");
}

#[test]
fn traces_read_what_they_write() {
    let steps = example();
    assert_eq!(parse_trace(&trace_lines(&steps)).unwrap(), steps);
    // Typed by hand: upper case, spaces between bytes, blank lines.
    let typed = "{\"dir\":\"out\",\"data\":\"EC DC 00\"}\n\n{\"dir\": \"in\", \"data\": \"ee\"}\n";
    assert_eq!(
        parse_trace(typed).unwrap(),
        vec![
            TraceStep::new(TraceDir::Out, vec![0xEC, 0xDC, 0x00]),
            TraceStep::new(TraceDir::In, vec![0xEE])
        ]
    );
    assert_eq!(
        trace_lines(&parse_trace(typed).unwrap()),
        "{\"dir\":\"out\",\"data\":\"ecdc00\"}\n{\"dir\":\"in\",\"data\":\"ee\"}\n"
    );
    // Errors name the line.
    let e =
        parse_trace("{\"dir\":\"out\",\"data\":\"00\"}\n{\"dir\":\"sideways\",\"data\":\"00\"}")
            .unwrap_err();
    assert!(e.starts_with("line 2:"), "{e}");
    let e = parse_trace("{\"dir\":\"out\",\"data\":\"abc\"}").unwrap_err();
    assert!(e.contains("3 hex digits"), "{e}");
    let e = parse_trace("{\"dir\":\"out\",\"data\":\"zz\"}").unwrap_err();
    assert!(e.contains("not a hex digit"), "{e}");
    assert!(ReplayIo::from_trace("not json").is_err());
}

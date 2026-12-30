//! The firmware update against the description's golden packets and mock scenarios
//! (section 13), on a scripted panel.

use super::mock::{MockPanel, Script};
use super::*;
use crate::transport::mock::{Event, MockBus, Reply};

/// Section 13's packets: the leading bytes, then zeros to 65.
const ENTER: &[u8] = &[0xEC, 0x10, 0xAA, 0x41, 0x53, 0x55, 0x53, 0xAA];
const INFO: &[u8] = &[0xEC, 0x8C];
const ERASE: &[u8] = &[
    0xEC, 0x20, 0x02, 0x01, 0x01, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0xF0, 0x7F, 0x00,
];
const ANNOUNCE: &[u8] = &[0xEC, 0x7F, 0x01, 0x00, 0xF0, 0x7F, 0x00];
const RESET: &[u8] = &[0xEC, 0x2F, 0x44, 0x65, 0x76, 0x52, 0x73, 0x74];
/// The stock file's first eight bytes: its vector table.
const VECTORS: [u8; 8] = [0x00, 0x00, 0x01, 0x20, 0x9D, 0x76, 0x00, 0x70];

/// `lead` followed by `zeros` zero bytes, as section 13 writes a packet.
fn golden(lead: &[u8], zeros: usize) -> Vec<u8> {
    let mut v = lead.to_vec();
    v.resize(lead.len() + zeros, 0);
    assert_eq!(v.len(), REPORT_LEN);
    v
}

fn all_five() -> Vec<Vec<u8>> {
    vec![
        golden(ENTER, 57),
        golden(INFO, 63),
        golden(ERASE, 51),
        golden(ANNOUNCE, 58),
        golden(RESET, 57),
    ]
}

/// Writes the Sum32 into the last word.
fn seal(b: &mut [u8]) {
    let (sum, _) = sum32(b).unwrap();
    let n = b.len();
    b[n - 4..].copy_from_slice(&sum.to_le_bytes());
}

/// A synthetic image that passes the checks: section 13's zero image with the
/// project string, the stock vector table, some contents, the patch's markers
/// (patched or stock) and its Sum32.
fn image(patched: bool) -> Vec<u8> {
    let mut b = vec![0u8; IMAGE_LEN];
    b[..8].copy_from_slice(&VECTORS);
    b[0x300..0x30F].copy_from_slice(b"ALDR4-S7R7-0109");
    for (i, x) in b[0x1000..0x3000].iter_mut().enumerate() {
        *x = (i * 7) as u8;
    }
    for m in &MARKERS {
        let bytes = if patched { m.patched } else { m.stock };
        b[m.at..m.at + bytes.len()].copy_from_slice(bytes);
    }
    seal(&mut b);
    b
}

fn sha(b: &[u8]) -> String {
    hex(&Sha256::digest(b))
}

fn patched() -> CheckedImage {
    check(image(true)).unwrap()
}

/// The unpatched synthetic image, taken for stock (its own SHA-256 stands in for
/// ASUS's file, which the tests don't have).
fn stock() -> CheckedImage {
    let raw = image(false);
    let digest = sha(&raw);
    check_with(raw, &digest).unwrap()
}

fn custom() -> FirmwareConsent {
    FirmwareConsent::from_user_action().acknowledging_custom_firmware()
}

fn run(
    panel: &MockPanel,
    image: &CheckedImage,
    consent: FirmwareConsent,
) -> (Result<Flashed, FlashFailure>, Vec<Progress>) {
    let clock = panel.clock();
    let mut seen = Vec::new();
    let r = flash(&mut panel.link(), &*clock, image, consent, &mut |p| {
        seen.push(p)
    });
    (r, seen)
}

#[test]
fn golden_packets() {
    assert_eq!(packets::enter_update_mode().to_vec(), golden(ENTER, 57));
    assert_eq!(packets::flash_info().to_vec(), golden(INFO, 63));
    assert_eq!(packets::erase_image().to_vec(), golden(ERASE, 51));
    assert_eq!(packets::announce_image().to_vec(), golden(ANNOUNCE, 58));
    assert_eq!(packets::reset().to_vec(), golden(RESET, 57));
    assert_eq!((IMAGE_LEN, CHUNKS), (8_384_512, 2047));
}

#[test]
fn sum32_vectors() {
    assert_eq!(sum32(&[0x05, 0, 0, 0, 0x05, 0, 0, 0]), Ok((5, 5)));
    assert_eq!(
        sum32(&[0xFF, 0xFF, 0xFF, 0xFF, 0x02, 0, 0, 0, 0x01, 0, 0, 0]),
        Ok((1, 1))
    );
    let (computed, stored) = sum32(&[0xFF, 0xFF, 0xFF, 0xFF, 0x02, 0, 0, 0, 0x02, 0, 0, 0]).unwrap();
    assert_ne!(computed, stored);
    assert!(sum32(&[0x5A; 10]).is_err());
    assert_eq!(sum32(&vec![0u8; IMAGE_LEN]), Ok((0, 0)));
}

#[test]
fn the_two_kinds_of_file_are_told_apart_and_left_unchanged() {
    let raw = image(true);
    let img = check(raw.clone()).unwrap();
    assert_eq!(img.kind(), ImageKind::Patched0109);
    assert_eq!(img.bytes, raw, "the file is never changed");
    assert_eq!((img.version(), img.len()), ("0109", IMAGE_LEN));
    assert_eq!(img.sha256(), sha(&raw));
    assert_eq!(stock().kind(), ImageKind::Stock0109);
    // ASUS's file is known by its SHA-256 alone.
    assert_eq!(STOCK_SHA256.len(), 64);
    assert!(STOCK_SHA256.bytes().all(|b| b.is_ascii_hexdigit()));
}

#[test]
fn only_the_patchers_exact_output_counts_as_its_output() {
    // Section 12.1 and 13: the patcher's output for stock 0109.
    assert_eq!(
        PATCHER_OUTPUT_SHA256,
        "6b7311dd6bd1a93ef5a6dc6aeb6a1e3eded260316699782b797dc4f461e4483b"
    );
    // A file with both markers and a valid Sum32 is "patched", but not the
    // patcher's output: place 2 of section 12.2 isn't checked by the markers.
    let img = patched();
    assert_eq!(img.kind(), ImageKind::Patched0109);
    assert!(!img.is_patcher_output());
    assert!(!stock().is_patcher_output());
}

#[test]
fn wrong_files_are_refused_with_a_reason_and_nothing_is_sent() {
    let sealed = |f: &dyn Fn(&mut Vec<u8>)| {
        let mut b = image(true);
        f(&mut b);
        seal(&mut b);
        b
    };
    let cases: Vec<(Vec<u8>, &str)> = vec![
        (vec![0x5A; 10], "10 bytes"),
        (sealed(&|b| b.truncate(IMAGE_LEN - 4)), "exactly 8384512"),
        (sealed(&|b| b.extend([0; 4])), "exactly 8384512"),
        (
            {
                let mut b = image(true);
                b[IMAGE_LEN - 1] ^= 1;
                b
            },
            "checksum is wrong",
        ),
        // Section 13's all-zero image: a valid Sum32, but no project string.
        (vec![0u8; IMAGE_LEN], "ALDR4-S7R7-"),
        (sealed(&|b| b[0x300] = b'X'), "ALDR4-S7R7-"),
        (sealed(&|b| b[0x30B..0x30F].copy_from_slice(b"0110")), "version 0110"),
        (sealed(&|b| b[0x30F] = b'a'), "version 0109"),
        (sealed(&|b| b[4] = 0x9C), "start address"),
        (sealed(&|b| b[4..8].copy_from_slice(&0x0800_0001u32.to_le_bytes())), "start address"),
        (
            sealed(&|b| {
                let m = &MARKERS[1];
                b[m.at..m.at + m.stock.len()].copy_from_slice(m.stock);
            }),
            "only in part",
        ),
        (image(false), "not ASUS's file"),
    ];
    for (bytes, why) in cases {
        let panel = MockPanel::new(Script::default());
        let err = check(bytes).map(|img| run(&panel, &img, custom())).unwrap_err();
        assert!(err.contains(why), "{why:?} not in {err:?}");
        assert!(panel.bus().events().is_empty(), "{why}: something was sent");
        assert!(panel.opened().is_empty());
    }
}

#[test]
fn happy_path_from_normal_mode() {
    let panel = MockPanel::new(Script::default());
    let img = patched();
    let (r, seen) = run(&panel, &img, custom());
    let done = r.unwrap();
    assert!(!done.from_update_mode && done.came_back);
    assert_eq!(done.flash_info, (1..=16).collect::<Vec<u8>>());
    // Commands 1 to 4, the data, then 6: nothing else, in that order.
    assert_eq!(panel.bus().hid_writes(), all_five());
    let raw = image(true);
    let bulk = panel.bus().bulk_writes();
    assert_eq!(bulk.len(), CHUNKS);
    for (n, (ep, data)) in bulk.iter().enumerate() {
        assert_eq!(*ep, 0x02);
        assert_eq!(data.as_slice(), &raw[n * 0x1000..n * 0x1000 + 0x1000], "chunk {n}");
    }
    assert_eq!(&bulk[0].1[..8], &VECTORS);
    assert_eq!(&bulk[CHUNKS - 1].1[0xFFC..], &img.sum32().to_le_bytes());
    // Each chunk only after the previous one's EE 01, the restart only after all.
    let mut acked = true;
    let mut acks = 0;
    for e in panel.bus().events() {
        match e {
            Event::BulkWrite { timeout, .. } => {
                assert!(acked, "a chunk before the previous acknowledgement");
                assert_eq!(timeout, BULK_TIMEOUT);
                acked = false;
            }
            Event::HidRead { data: Some(d), .. } if d[..2] == [0xEE, 0x01] => {
                acked = true;
                acks += 1;
            }
            Event::HidWrite(p) if p[1] == 0x2F => assert_eq!(acks, CHUNKS),
            _ => {}
        }
    }
    assert_eq!(panel.opened(), vec![PanelMode::Normal, PanelMode::Update]);
    assert_eq!(panel.mode(), Some(PanelMode::Normal));
    let mut stages: Vec<Stage> = seen.iter().map(|p| p.stage).collect();
    stages.dedup();
    assert_eq!(
        stages,
        [
            Stage::Starting,
            Stage::EnteringUpdateMode,
            Stage::WaitingForUpdateMode,
            Stage::Connecting,
            Stage::ReadingInfo,
            Stage::Erasing,
            Stage::Announcing,
            Stage::Writing,
            Stage::Restarting,
            Stage::WaitingForPanel,
            Stage::Done,
        ]
    );
    let writing: Vec<usize> = seen
        .iter()
        .filter(|p| p.stage == Stage::Writing)
        .map(|p| p.chunks_done)
        .collect();
    assert_eq!(writing, (0..=CHUNKS).collect::<Vec<_>>());
    assert!(seen.iter().all(|p| p.chunks_total == CHUNKS));
}

#[test]
fn a_stuck_panel_is_flashed_from_update_mode_without_the_entry_command() {
    let panel = MockPanel::new(Script {
        start: Some(PanelMode::Update),
        ..Script::default()
    });
    let (r, _) = run(&panel, &stock(), FirmwareConsent::from_user_action());
    let done = r.unwrap();
    assert!(done.from_update_mode && done.came_back);
    assert_eq!(panel.bus().hid_writes(), all_five()[1..].to_vec());
    assert_eq!(panel.bus().bulk_writes().len(), CHUNKS);
    assert_eq!(panel.opened(), vec![PanelMode::Update]);
}

#[test]
fn a_missing_chunk_acknowledgement_stops_everything_before_the_restart() {
    let panel = MockPanel::new(Script {
        acks: Some(5),
        ..Script::default()
    });
    let (r, seen) = run(&panel, &patched(), custom());
    let err = r.unwrap_err();
    assert_eq!(panel.bus().bulk_writes().len(), 6, "no chunk after the unacknowledged one");
    assert_eq!(panel.bus().hid_writes(), all_five()[..4].to_vec(), "no restart");
    assert_eq!((err.stage, err.erased, err.chunks_done), (Stage::Writing, true, 5));
    assert!(err.reason.contains("chunk 6 of 2047"), "{}", err.reason);
    assert!(err.advice().contains("Restore ASUS firmware"));
    assert_eq!(seen.last().unwrap().chunks_done, 5);
    // It waited 30 s for the acknowledgement, in 1 s reads.
    let ev = panel.bus().events();
    let last = ev.iter().rposition(|e| matches!(e, Event::BulkWrite { .. })).unwrap();
    let waits = ev[last..]
        .iter()
        .filter(|e| matches!(e, Event::HidRead { timeout, data: None } if *timeout == CHUNK_ACK_READ))
        .count();
    assert_eq!(waits, 30);
    assert!(!matches!(ev.last(), Some(Event::HidWrite(_) | Event::BulkWrite { .. })));
}

#[test]
fn a_failed_or_short_chunk_stops_too() {
    let panel = MockPanel::new(Script::default());
    // Chunk 3 is cut short.
    let bus = panel.bus().clone();
    let img = patched();
    let clock = panel.clock();
    let mut link = panel.link();
    let mut chunk_no = 0;
    let err = flash(&mut link, &*clock, &img, custom(), &mut |p| {
        if p.stage == Stage::Writing && p.chunks_done == 3 && chunk_no == 0 {
            chunk_no = 3;
            bus.fail_bulk_writes(1, crate::transport::mock::Fail::Short(100));
        }
    })
    .unwrap_err();
    assert_eq!(err.chunks_done, 3);
    assert!(err.reason.contains("only 100 of 4096"), "{}", err.reason);
    assert_eq!(panel.bus().bulk_writes().len(), 4);
    assert_eq!(panel.bus().hid_writes(), all_five()[..4].to_vec());
}

#[test]
fn a_wrong_chunk_size_means_no_data() {
    let panel = MockPanel::new(Script {
        announce_chunk: 2048,
        ..Script::default()
    });
    let err = run(&panel, &patched(), custom()).0.unwrap_err();
    assert!(panel.bus().bulk_writes().is_empty());
    assert_eq!(panel.bus().hid_writes(), all_five()[..4].to_vec());
    assert_eq!((err.stage, err.erased), (Stage::Announcing, true));
}

#[test]
fn a_refused_erase_stops_before_the_announcement() {
    let panel = MockPanel::new(Script {
        erase_status: 0x01,
        ..Script::default()
    });
    let err = run(&panel, &patched(), custom()).0.unwrap_err();
    assert!(panel.bus().bulk_writes().is_empty());
    assert_eq!(panel.bus().hid_writes(), all_five()[..3].to_vec());
    assert_eq!((err.stage, err.erased), (Stage::Erasing, true));
    assert!(err.reason.contains("refused the erase"), "{}", err.reason);
}

#[test]
fn a_lost_answer_to_the_restart_is_no_failure_when_the_panel_comes_back() {
    let panel = MockPanel::new(Script {
        restart_answer: None,
        ..Script::default()
    });
    let done = run(&panel, &patched(), custom()).0.unwrap();
    assert!(done.came_back);
    assert_eq!(panel.bus().hid_writes(), all_five());
    // Lost, and the panel doesn't come back: what it runs is unknown.
    let panel = MockPanel::new(Script {
        restart_answer: None,
        comes_back: false,
        ..Script::default()
    });
    let err = run(&panel, &patched(), custom()).0.unwrap_err();
    assert_eq!((err.stage, err.erased, err.chunks_done), (Stage::WaitingForPanel, true, CHUNKS));
    assert!(err.reason.contains("didn't come back"), "{}", err.reason);
    // Refused: a failure, the panel isn't waited for.
    let panel = MockPanel::new(Script {
        restart_answer: Some(0x01),
        ..Script::default()
    });
    let err = run(&panel, &patched(), custom()).0.unwrap_err();
    assert_eq!((err.stage, err.erased), (Stage::Restarting, true));
    assert!(err.reason.contains("refused the restart"), "{}", err.reason);
}

#[test]
fn an_unexpected_reply_stops_without_writing() {
    let panel = MockPanel::new(Script {
        start: Some(PanelMode::Update),
        ..Script::default()
    });
    // The flash-info request is answered as if it were another command.
    panel.bus().respond(|e| match e {
        Event::HidWrite(p) if p[1] == 0x8C => vec![Reply::Hid(vec![0xEC, 0x20, 0x00])],
        _ => vec![],
    });
    let err = run(&panel, &stock(), FirmwareConsent::from_user_action()).0.unwrap_err();
    assert_eq!(panel.bus().hid_writes(), vec![golden(INFO, 63)]);
    assert_eq!((err.stage, err.erased), (Stage::ReadingInfo, false));
    assert!(err.reason.contains("unexpected answer"), "{}", err.reason);
    assert!(err.advice().contains("Nothing was written"));
}

#[test]
fn a_panel_that_stays_in_normal_mode_gets_nothing_more() {
    let panel = MockPanel::new(Script {
        enters_update_mode: false,
        answers_entry: true,
        ..Script::default()
    });
    let err = run(&panel, &patched(), custom()).0.unwrap_err();
    assert_eq!(panel.bus().hid_writes(), vec![golden(ENTER, 57)]);
    assert_eq!((err.stage, err.erased), (Stage::WaitingForUpdateMode, false));
    assert_eq!(panel.opened(), vec![PanelMode::Normal]);
}

#[test]
fn the_glacial_and_missing_panels_are_refused_before_anything_is_sent() {
    for (script, why) in [
        (
            Script {
                start: None,
                glacial: true,
                ..Script::default()
            },
            "Glacial",
        ),
        (
            Script {
                start: None,
                ..Script::default()
            },
            "No X870E Extreme",
        ),
    ] {
        let panel = MockPanel::new(script);
        let err = run(&panel, &patched(), custom()).0.unwrap_err();
        assert!(err.reason.contains(why), "{}", err.reason);
        assert!(!err.erased);
        assert!(panel.bus().events().is_empty());
        assert!(panel.opened().is_empty());
    }
    let two = Present {
        normal: 1,
        update: 1,
        glacial: 0,
    };
    assert!(two.start().unwrap_err().contains("More than one"));
    // Only the Extreme's screen is offered the update, never the Glacial's.
    let info = |id: &str| LcdInfo {
        id: id.into(),
        name: "x".into(),
        vendor: "ASUS".into(),
        driver: DRIVER.into(),
        location: "mock".into(),
        serial: None,
        firmware: None,
        width: 720,
        height: 1280,
        shape: crate::device::LcdShape::Rectangle,
    };
    assert!(is_extreme(&info("asus_rog_lcd:0b05:1c83:ABC")));
    assert!(!is_extreme(&info("asus_rog_lcd:0b05:1d93:ABC")));
    assert!(!is_extreme(&info("asus_rog_lcd:0b05:1c82:ABC")));
}

#[test]
fn the_patched_image_needs_its_own_acknowledgement() {
    let panel = MockPanel::new(Script::default());
    let err = run(&panel, &patched(), FirmwareConsent::from_user_action()).0.unwrap_err();
    assert!(err.reason.contains("third-party"), "{}", err.reason);
    assert!(panel.bus().events().is_empty());
}

#[test]
fn only_the_five_commands_can_go_out_each_at_its_step() {
    let img = patched();
    let bus = MockBus::new();
    let clock = bus.clock();
    let (mut hid, mut bulk) = (bus.hid(), bus.bulk());
    let mut gate = Gate::new(&img, PanelMode::Normal);
    let good: Vec<[u8; REPORT_LEN]> = Command::ALL.iter().map(|c| c.packet()).collect();
    // Every command byte, with and without the entry key; erases of other ranges and
    // kinds; the normal mode's announcements; other lengths; other restart keys.
    let mut bad: Vec<[u8; REPORT_LEN]> = Vec::new();
    for cmd in 0..=255u8 {
        bad.push(report(cmd, &[]));
        bad.push(report(cmd, &ENTER_KEY));
        bad.push(report(cmd, &RESET_KEY));
    }
    let erase = |f: &dyn Fn(&mut [u8; REPORT_LEN])| {
        let mut p = packets::erase_image();
        f(&mut p);
        p
    };
    bad.push(erase(&|p| p[5..9].copy_from_slice(&0u32.to_le_bytes())));
    bad.push(erase(&|p| p[5..9].copy_from_slice(&0x0008_0000u32.to_le_bytes())));
    bad.push(erase(&|p| p[5..9].copy_from_slice(&0x0090_0000u32.to_le_bytes())));
    bad.push(erase(&|p| p[10..14].copy_from_slice(&0x0080_0000u32.to_le_bytes())));
    bad.push(erase(&|p| p[10..14].copy_from_slice(&0x0400_0000u32.to_le_bytes())));
    bad.push(erase(&|p| p[2] = 0x01));
    bad.push(erase(&|p| p[4] = 0x02));
    bad.push(erase(&|p| p[9] = 0x01));
    bad.push(erase(&|p| p[20] = 0x01));
    for kind in [0x00, 0x02, 0x03] {
        let mut p = packets::announce_image();
        p[2] = kind;
        bad.push(p);
    }
    let mut p = packets::announce_image();
    p[3..7].copy_from_slice(&0x0080_0000u32.to_le_bytes());
    bad.push(p);
    let mut p = packets::reset();
    p[8] = b'!';
    bad.push(p);
    bad.retain(|p| !good.contains(p));
    assert!(bad.len() > 700);

    for step in [Command::Enter, Command::Info, Command::Erase, Command::Announce] {
        for p in bad.iter().chain(good.iter().filter(|p| **p != step.packet())) {
            assert!(gate.send(&mut hid, &*clock, p).is_err(), "{:02x?} at {step:?}", &p[..4]);
        }
        assert!(gate.send(&mut hid, &*clock, &[0xEC, 0x8C]).is_err(), "a short report");
        assert!(gate.send_chunk(&mut bulk, 0).is_err());
        gate.send(&mut hid, &*clock, &step.packet()).unwrap();
        assert!(gate.send(&mut hid, &*clock, &step.packet()).is_err(), "not again before its reply");
        gate.acknowledged();
    }
    let reset = packets::reset();
    for n in 0..CHUNKS {
        assert!(gate.send(&mut hid, &*clock, &reset).is_err(), "restart before chunk {n}");
        assert!(gate.send_chunk(&mut bulk, n + 1).is_err());
        gate.send_chunk(&mut bulk, n).unwrap();
        assert!(gate.send_chunk(&mut bulk, n + 1).is_err(), "chunk {} before chunk {n}'s ack", n + 1);
        assert!(gate.send(&mut hid, &*clock, &reset).is_err());
        gate.acknowledged();
    }
    assert!(gate.send_chunk(&mut bulk, CHUNKS).is_err(), "no chunk 2048");
    gate.send(&mut hid, &*clock, &reset).unwrap();
    gate.acknowledged();
    for p in &good {
        assert!(gate.send(&mut hid, &*clock, p).is_err(), "nothing after the restart");
    }
    assert_eq!(bus.hid_writes(), all_five());
    let chunks = bus.bulk_writes();
    assert_eq!(chunks.len(), CHUNKS);
    assert!(chunks.iter().all(|(ep, d)| *ep == 0x02 && d.len() == 0x1000));

    // After a failure nothing goes out at all.
    let mut gate = Gate::new(&img, PanelMode::Update);
    gate.stop();
    assert!(gate.send(&mut hid, &*clock, &packets::flash_info()).is_err());
    assert!(gate.send_chunk(&mut bulk, 0).is_err());
}

#[test]
fn the_display_driver_still_refuses_every_firmware_command() {
    for p in Command::ALL.map(Command::packet) {
        assert!(super::super::check_report(&p, false).is_err(), "{:02x?}", &p[..2]);
        assert!(super::super::check_report(&p, true).is_err(), "{:02x?}", &p[..2]);
    }
}

//! The keyboard against the description's golden packets 5 to 8 (section 13), the look
//! of section 2.2 and the sequences of 7.2, with a stand-in for the BIOS
//! ([`FakeBios`]) and for the Linux module's files (a folder of four files).

use super::files::tests::folder;
use super::gate::tests::{FakeBios, FakeClock, golden_table};
use super::gate::Method;
use super::*;
use std::time::Instant;

const KEYBOARD_CMD: u32 = 0x20009;
const DEFAULT_CMD: u32 = 0x20008;

const BLUE: Rgb = Rgb::new(0, 0, 0xFF);
const RED: Rgb = Rgb::new(0xFF, 0, 0);

/// The look on an HP with the class and rights, in a process of its own.
fn look(bios: &FakeBios, clock: &FakeClock) -> Detected {
    look_in(&Arc::default(), bios, clock)
}

/// The same in `process`.
fn look_in(process: &Arc<Process>, bios: &FakeBios, clock: &FakeClock) -> Detected {
    look_bios(Arc::clone(process), Some("HP"), || Ok(()), true, bios.clone(), clock.clone(), "BIOS (test)")
}

fn opened(bios: &FakeBios, clock: &FakeClock) -> Box<dyn Device> {
    opened_in(&Arc::default(), bios, clock)
}

fn opened_in(process: &Arc<Process>, bios: &FakeBios, clock: &FakeClock) -> Box<dyn Device> {
    let found = look_in(process, bios, clock);
    assert!(found.notes.is_empty(), "{:?}", found.notes);
    let device = found.device.expect("opened");
    bios.clear();
    device
}

/// The note of a look while the keyboard's use is ended for `why`.
fn ended_note(why: &str) -> String {
    format!(
        "HP OMEN laptop keyboard: not opened: Candela stopped using it ({why}). It calls nothing until you look for \
         devices again, reconnect the keyboard, or turn it or its module off and on."
    )
}

/// The calls the stand-in saw as (method, command, query), and the data of the writes.
fn calls(bios: &FakeBios) -> Vec<(Method, u32, u32)> {
    bios.calls().into_iter().map(|(m, c, q, _)| (m, c, q)).collect()
}

const READ: (Method, u32, u32) = (Method::Int128, KEYBOARD_CMD, 0x02);
const WRITE: (Method, u32, u32) = (Method::Int0, KEYBOARD_CMD, 0x03);

/// The look of section 2.2 in the order of 7.2, and nothing written.
#[test]
fn the_look_asks_support_type_and_table_and_writes_nothing() {
    let (bios, clock) = (FakeBios::default(), FakeClock::new());
    let found = look(&bios, &clock);
    assert!(found.device.is_some() && found.notes.is_empty());
    assert_eq!(
        calls(&bios),
        [(Method::Int4, KEYBOARD_CMD, 0x01), (Method::Int4, DEFAULT_CMD, 0x2B), READ],
        "support, keyboard type, colour table"
    );
    assert!(bios.calls().iter().all(|c| c.3.is_empty()), "the reads send no data");
    let d = found.device.unwrap();
    assert_eq!(d.info().id, "hp_omen_laptop:keyboard");
    assert_eq!((d.info().vendor.as_str(), d.info().name.as_str()), ("HP", "OMEN laptop keyboard"));
    assert_eq!(d.info().kind, DeviceKind::Keyboard);
    assert_eq!(d.zones().len(), 1);
    assert_eq!(d.zones()[0].led_names, ["Left", "WASD", "Middle", "Right"]);
}

/// Section 2.2 as the description decides it for Candela: support bit 0, a keyboard
/// type that isn't per key (types 00 and 01 count as four zones, question 4), table
/// byte 0 = 03. Anything else isn't opened, and has its reason.
#[test]
fn only_a_four_zone_keyboard_is_opened() {
    for kind in [0x00, 0x01, 0x02] {
        let (bios, clock) = (FakeBios::default(), FakeClock::new());
        bios.with(|s| s.kind[0] = kind);
        assert!(look(&bios, &clock).device.is_some(), "type {kind:02X}");
    }
    // A keyboard that answers but isn't one to light is refused; a call that fails
    // also ends the use until the user asks (`ends`).
    let refused = |set: &dyn Fn(&mut gate::tests::FakeState), says: &str, asked: usize, ends: bool| {
        let (bios, clock, process) = (FakeBios::default(), FakeClock::new(), Arc::<Process>::default());
        bios.with(set);
        let found = look_in(&process, &bios, &clock);
        assert!(found.device.is_none(), "{says}");
        assert_eq!(found.notes.len(), 1);
        assert!(found.notes[0].starts_with("HP OMEN laptop keyboard: not opened: ") && found.notes[0].contains(says), "{:?}", found.notes);
        assert_eq!(bios.calls().len(), asked, "{says}");
        assert!(calls(&bios).iter().all(|c| *c != WRITE));
        assert_eq!(process.ended().is_some(), ends, "{says}");
    };
    refused(&|s| s.support[0] = 0x06, "no colour light", 1, false);
    refused(&|s| s.support[0] = 0x00, "no colour light", 1, false);
    refused(&|s| s.kind[0] = 0x03, "a light for every key", 2, false);
    for kind in [0x04, 0x10, 0xFF] {
        refused(&|s| s.kind[0] = kind, "doesn't know", 2, false);
    }
    for byte0 in [0x00, 0x02, 0x04, 0xFF] {
        refused(&|s| s.table[0] = byte0, "byte 0", 3, false);
    }
    for code in [1, 2, 3, 4, 5, 6, 7, 46] {
        refused(&|s| s.code = code, &format!("return code {code}"), 1, true);
    }
    refused(&|s| s.broken = true, "WMI call failed", 1, true);
}

/// Before the BIOS is asked anything: an HP computer with the class, and
/// administrator rights.
#[test]
fn the_bios_is_asked_only_on_an_hp_with_the_class_and_rights() {
    let (bios, clock, process) = (FakeBios::default(), FakeClock::new(), Arc::<Process>::default());
    let p = || Arc::clone(&process);
    for maker in [None, Some("ASUSTeK COMPUTER INC."), Some("Dell Inc."), Some("HPE"), Some("")] {
        let found = look_bios(p(), maker, || panic!("the class isn't looked at"), true, bios.clone(), clock.clone(), "-");
        assert!(found.device.is_none() && found.notes.is_empty(), "{maker:?}");
    }
    let found = look_bios(p(), Some("HP"), || Err("no class".into()), true, bios.clone(), clock.clone(), "-");
    assert!(found.device.is_none() && found.notes.is_empty(), "an HP without OMEN: quiet");
    let found = look_bios(p(), Some("HP"), || Ok(()), false, bios.clone(), clock.clone(), "-");
    assert!(found.device.is_none());
    assert_eq!(found.notes, ["HP OMEN laptop keyboard: not opened: Candela needs administrator rights to call the laptop's BIOS"]);
    assert!(bios.calls().is_empty(), "nothing called");
    for maker in ["HP", " hp\n", "Hewlett-Packard", "HEWLETT-PACKARD"] {
        assert!(is_hp(maker), "{maker:?}");
    }
}

/// Golden packet 5: the right zone red, the others unchanged; read, then the same 128
/// bytes written with bytes 25–27 changed. Then nothing while nothing changes.
#[test]
fn golden_packet_5_the_right_zone_red() {
    let (bios, clock) = (FakeBios::default(), FakeClock::new());
    let mut d = opened(&bios, &clock);
    d.start().unwrap();
    assert!(bios.calls().is_empty(), "nothing at start");
    // Left, WASD, Middle, Right: only the right one changes.
    d.write_frame(&[BLUE, BLUE, BLUE, RED]).unwrap();
    let seen = bios.calls();
    assert_eq!(calls(&bios), [READ, WRITE]);
    let mut want = golden_table();
    want[25..28].copy_from_slice(&[0xFF, 0x00, 0x00]);
    assert_eq!(seen[1].3, want.to_vec(), "every other byte exactly as read");
    bios.clear();
    d.write_frame(&[BLUE, BLUE, BLUE, RED]).unwrap();
    assert!(bios.calls().is_empty(), "the same again: nothing");
    // Forgotten: read again, and nothing written when the table has it already.
    d.forget_shown();
    d.write_frame(&[BLUE, BLUE, BLUE, RED]).unwrap();
    assert_eq!(calls(&bios), [READ]);
    bios.clear();
    // Each zone at its offset (section 9): z = 2 left, 3 WASD, 1 middle, 0 right.
    let (l, w, m, r) = (Rgb::new(1, 2, 3), Rgb::new(4, 5, 6), Rgb::new(7, 8, 9), Rgb::new(10, 11, 12));
    d.write_frame(&[l, w, m, r]).unwrap();
    let written = &bios.calls()[1].3;
    assert_eq!(written[25..37], [10, 11, 12, 7, 8, 9, 1, 2, 3, 4, 5, 6]);
    assert_eq!(written[..25], golden_table()[..25]);
    assert_eq!(written[37..], golden_table()[37..]);
    // Black is written as black: the light's switch (query 05) never goes out.
    bios.clear();
    d.write_frame(&[Rgb::BLACK; 4]).unwrap();
    assert_eq!(calls(&bios), [READ, WRITE]);
    assert!(bios.calls()[1].3[25..37].iter().all(|&b| b == 0));
    assert!(d.write_frame(&[RED; 3]).is_err(), "the wrong number of colours");
}

/// The pace: a write a second after the last at the soonest, even when the frames
/// come sooner; the reads of the table don't wait.
#[test]
fn writes_wait_a_second_after_the_last() {
    let (bios, clock) = (FakeBios::default(), FakeClock::new());
    let mut d = opened(&bios, &clock);
    let start = clock.now();
    d.write_frame(&[RED; 4]).unwrap();
    assert_eq!(clock.now(), start, "the first write doesn't wait");
    clock.pass(std::time::Duration::from_millis(400));
    d.write_frame(&[BLUE; 4]).unwrap();
    assert_eq!(clock.now(), start + EVERY);
    assert_eq!(calls(&bios), [READ, WRITE, READ, WRITE]);
}

/// 7.2's stop: the colours read when it was opened go back once, if Candela changed
/// them, into the table as it reads then; nothing when it didn't. A pause is such a
/// stop too, and a resume takes Candela's colours again.
#[test]
fn stop_gives_back_the_colours_it_found_once() {
    let (bios, clock) = (FakeBios::default(), FakeClock::new());
    let mut d = opened(&bios, &clock);
    d.start().unwrap();
    assert!(!d.stop_stores());
    d.stop().unwrap();
    assert!(bios.calls().is_empty(), "nothing changed: nothing at stop");
    d.start().unwrap();
    d.write_frame(&[RED; 4]).unwrap();
    // Something else changes an unknown byte meanwhile: it stays.
    bios.with(|s| s.table[100] ^= 0xFF);
    bios.clear();
    assert!(d.stop_stores(), "the service counts this stop");
    d.stop().unwrap();
    assert_eq!(calls(&bios), [READ, WRITE]);
    let mut back = golden_table();
    back[100] ^= 0xFF;
    assert_eq!(bios.calls()[1].3, back.to_vec(), "the colours it found, the rest as it reads now");
    bios.clear();
    assert!(!d.stop_stores());
    d.stop().unwrap();
    assert!(bios.calls().is_empty(), "once");
    // Resumed after a pause: Candela's colours go out again when a frame comes.
    d.start().unwrap();
    d.write_frame(&[RED; 4]).unwrap();
    assert_eq!(calls(&bios), [READ, WRITE]);
}

/// 7.2's wake: the wake's stop gives nothing back, and the first colour after it is
/// written only if the table holds others; the colours found at the first opening are
/// still the ones the real stop gives back.
#[test]
fn a_wake_costs_at_most_one_write_and_none_when_the_table_has_candelas_colours() {
    let (bios, clock) = (FakeBios::default(), FakeClock::new());
    let mut d = opened(&bios, &clock);
    d.start().unwrap();
    d.write_frame(&[RED; 4]).unwrap();
    bios.clear();
    // A wake where the BIOS kept the table: no write at all.
    d.stop_keeping().unwrap();
    d.start().unwrap();
    d.write_frame(&[RED; 4]).unwrap();
    assert_eq!(calls(&bios), [READ], "the table holds Candela's colours already");
    bios.clear();
    // A wake where it didn't: one write.
    bios.with(|s| s.table = golden_table());
    d.stop_keeping().unwrap();
    assert!(bios.calls().is_empty(), "nothing at the wake's stop");
    d.start().unwrap();
    d.write_frame(&[RED; 4]).unwrap();
    assert_eq!(calls(&bios), [READ, WRITE]);
    bios.clear();
    // The real stop gives back what the first opening found.
    assert!(d.stop_stores());
    d.stop().unwrap();
    assert_eq!(calls(&bios), [READ, WRITE]);
    assert_eq!(bios.calls()[1].3, golden_table().to_vec());
}

/// The stop would write only while Candela's colours show: not when it changed
/// nothing, nor when it shows the colours found already, nor after its use ended.
#[test]
fn stop_stores_says_when_the_stop_would_write() {
    let (bios, clock) = (FakeBios::default(), FakeClock::new());
    let mut d = opened(&bios, &clock);
    d.start().unwrap();
    assert!(!d.stop_stores(), "nothing written");
    d.write_frame(&[RED; 4]).unwrap();
    assert!(d.stop_stores());
    d.write_frame(&[BLUE; 4]).unwrap();
    assert!(!d.stop_stores(), "it shows the colours it had");
    d.write_frame(&[RED; 4]).unwrap();
    bios.with(|s| s.broken = true);
    assert!(d.write_frame(&[Rgb::WHITE; 4]).is_err());
    assert!(!d.stop_stores(), "ended: nothing goes out");
}

/// One write a second holds across openings: a stop, a new look, then a frame, and
/// the frame's write waits until a second after the stop's.
#[test]
fn a_new_openings_first_write_waits_a_second_after_the_stops() {
    let (bios, clock, process) = (FakeBios::default(), FakeClock::new(), Arc::<Process>::default());
    let mut d = opened_in(&process, &bios, &clock);
    d.start().unwrap();
    d.write_frame(&[RED; 4]).unwrap();
    clock.pass(EVERY * 2);
    d.stop().unwrap();
    let gave_back = clock.now();
    drop(d);
    let mut again = opened_in(&process, &bios, &clock);
    again.start().unwrap();
    again.write_frame(&[RED; 4]).unwrap();
    assert_eq!(calls(&bios), [READ, WRITE]);
    assert_eq!(clock.now(), gave_back + EVERY, "a second after the stop's write, not at once");
}

/// A failed call or a return code other than 0 ends its use (section 3.2): nothing
/// more goes out, not a frame, not a start, not the stop's write, and for the whole
/// process: a new look answers at once without asking anything, until the user asks
/// for the keyboard again.
#[test]
fn a_failed_call_ends_its_use() {
    let (bios, clock, process) = (FakeBios::default(), FakeClock::new(), Arc::<Process>::default());
    let mut d = opened_in(&process, &bios, &clock);
    d.write_frame(&[RED; 4]).unwrap();
    bios.with(|s| s.code = 3);
    bios.clear();
    let e = d.write_frame(&[BLUE; 4]).unwrap_err();
    assert!(
        matches!(&e, DeviceError::NotAnswering(t) if t.contains("return code 3") && t.ends_with(UNTIL_ASKED)),
        "{e}"
    );
    assert_eq!(calls(&bios), [READ], "the read failed: no write");
    bios.with(|s| s.code = 0);
    bios.clear();
    assert!(matches!(d.write_frame(&[Rgb::WHITE; 4]), Err(DeviceError::NotAnswering(_))));
    assert!(matches!(d.start(), Err(DeviceError::NotAnswering(_))));
    d.stop().unwrap();
    assert!(bios.calls().is_empty(), "nothing more");
    // A look meanwhile, from any user's scan: at once, nothing asked.
    let found = look_in(&process, &bios, &clock);
    assert!(found.device.is_none() && bios.calls().is_empty());
    let why = found.ended.expect("ended");
    assert!(why.contains("return code 3"), "{why}");
    assert_eq!(found.notes, [ended_note(&why)]);
    // The user asked: looked for again.
    process.look_again();
    let found = look_in(&process, &bios, &clock);
    assert!(found.device.is_some() && found.ended.is_none());
    assert_eq!(bios.calls().len(), 3);
    // A stop whose write fails is said and not tried again.
    let (bios, clock) = (FakeBios::default(), FakeClock::new());
    let mut d = opened(&bios, &clock);
    d.write_frame(&[RED; 4]).unwrap();
    bios.with(|s| s.broken = true);
    bios.clear();
    assert!(d.stop().is_err());
    assert_eq!(calls(&bios), [READ]);
    bios.with(|s| s.broken = false);
    bios.clear();
    assert!(d.stop().is_ok());
    assert!(d.start().is_err());
    assert!(bios.calls().is_empty());
}

/// The lead's decision: still colours only, at the pace of a device that may store.
#[test]
fn still_colours_only_at_the_pace_of_a_device_that_may_store() {
    let (bios, clock) = (FakeBios::default(), FakeClock::new());
    let d = opened(&bios, &clock);
    let caps = d.capabilities();
    assert_eq!(caps.output.still(), Some(EVERY));
    assert!(caps.output.max_fps().is_none() && caps.keepalive_ms.is_none());
    assert_eq!(caps.notes, [NOTE]);
    assert_eq!(d.still_wear(), StillWear::MAY_STORE);
    assert_eq!(d.resend(), Resend::NEVER);
    assert!(!d.sleep_lighting().any());
    assert!(d.own_effects().is_empty() && d.options().is_empty() && d.fan_channels().is_empty());
    assert!(bios.calls().is_empty());
}

/// Not a HID device: no USB ids, so detection and device rules never reach it; the
/// service looks for it itself.
#[test]
fn no_device_rule_can_reach_it() {
    let d = crate::descriptor(DRIVER).unwrap();
    assert!(matches!(d.open, crate::Open::Firmware) && d.devices.is_empty() && d.parts.is_empty());
    assert!(d.experimental && d.has(crate::Control::Lighting) && d.controls.len() == 1);
    assert!(crate::hid_devices().iter().all(|e| e.driver != DRIVER));
    assert!(crate::supported_devices().iter().all(|e| e.driver != DRIVER));
    // A rule like any HP id finds no device of this driver.
    for pid in [0x0000, 0x84FD, 0xFFFF] {
        assert!(crate::rules::known_hid(crate::rules::UsbId { vid: 0x103C, pid }).is_none_or(|e| e.driver != DRIVER));
    }
}

/// A look that doesn't come back within its deadline counts as failed: the scan waits
/// no longer, the keyboard's use ends with "the BIOS didn't answer", and the look's
/// thread is left alone.
#[test]
fn the_look_is_waited_for_no_longer_than_its_deadline() {
    let (bios, clock, process) = (FakeBios::default(), FakeClock::new(), Arc::<Process>::default());
    let held = bios.hold.lock().unwrap();
    let (b, c, p) = (bios.clone(), clock.clone(), Arc::clone(&process));
    let asked = Instant::now();
    let found = within(&process, Duration::from_millis(100), move || look_in(&p, &b, &c));
    assert!(asked.elapsed() < Duration::from_secs(5));
    assert!(found.device.is_none());
    assert_eq!(found.ended.as_deref(), Some(DIDNT_ANSWER), "it waits for the user, listed");
    assert_eq!(found.notes, [ended_note(DIDNT_ANSWER)]);
    assert_eq!(process.ended().as_deref(), Some(DIDNT_ANSWER));
    // Nothing more while it is ended, even once the hung call came back.
    drop(held);
    let found = look_in(&process, &bios, &clock);
    assert_eq!(found.ended.as_deref(), Some(DIDNT_ANSWER));
}

/// While a call is still out (one of an earlier opening that never came back, and the
/// user asked again meanwhile), the look asks nothing at all, not even the class, and
/// answers at once that the keyboard waits; that holds after the call came back too,
/// until the user asks again.
#[test]
fn while_a_call_is_still_out_the_look_asks_nothing() {
    let (bios, clock, process) = (FakeBios::default(), FakeClock::new(), Arc::<Process>::default());
    let held = bios.hold.lock().unwrap();
    let mut stuck = Gated::new(bios.clone(), clock.clone(), Arc::clone(&process)).with_deadline(Duration::from_millis(20));
    assert!(stuck.ask(Ask::Support).unwrap_err().starts_with(DIDNT_ANSWER));
    process.look_again();
    let classes = std::cell::Cell::new(0);
    let asked = Instant::now();
    let found = look_bios(Arc::clone(&process), Some("HP"), || {
        classes.set(classes.get() + 1);
        Ok(())
    }, true, bios.clone(), clock.clone(), "BIOS (test)");
    assert!(asked.elapsed() < Duration::from_secs(1), "at once");
    assert_eq!(classes.get(), 0, "the class isn't read");
    assert!(found.device.is_none());
    assert_eq!(found.ended.as_deref(), Some(gate::STILL_OUT));
    assert_eq!(found.notes, [ended_note(gate::STILL_OUT)]);
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(30);
    while bios.calls().is_empty() {
        assert!(Instant::now() < deadline, "the stuck call came back");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(bios.calls().len(), 1, "only the stuck call reached the BIOS");
    assert_eq!(look_in(&process, &bios, &clock).ended.as_deref(), Some(gate::STILL_OUT));
    assert_eq!(bios.calls().len(), 1);
}

/// A look whose call fails answers that the keyboard waits for the user (so the
/// service keeps it listed, with its Reconnect); a look that finds another keyboard
/// doesn't.
#[test]
fn a_look_whose_call_fails_answers_that_the_keyboard_waits() {
    let (bios, clock, process) = (FakeBios::default(), FakeClock::new(), Arc::<Process>::default());
    bios.with(|s| s.code = 3);
    let (b, c, p) = (bios.clone(), clock.clone(), Arc::clone(&process));
    let found = within(&process, DEADLINE, move || look_in(&p, &b, &c));
    assert!(found.device.is_none());
    let why = found.ended.expect("it waits");
    assert!(why.contains("return code 3"), "{why}");
    assert_eq!(found.notes, [ended_note(&why)]);
    // Another keyboard (type 03): refused, nothing ended, nothing kept listed.
    let (bios, process) = (FakeBios::default(), Arc::<Process>::default());
    bios.with(|s| s.kind = [0x03, 0, 0, 0]);
    let (b, c, p) = (bios.clone(), clock.clone(), Arc::clone(&process));
    let found = within(&process, DEADLINE, move || look_in(&p, &b, &c));
    assert!(found.device.is_none() && found.ended.is_none());
    assert_eq!(found.notes.len(), 1);
}

/// `detect()` keeps its state in the process's one [`gate::process`]: while that is
/// ended it answers at once, without looking at anything.
#[cfg(any(windows, target_os = "linux"))]
#[test]
fn detect_uses_the_processs_shared_state() {
    struct AskedAgain;
    impl Drop for AskedAgain {
        fn drop(&mut self) {
            look_again();
        }
    }
    let _again = AskedAgain;
    gate::process().end("a test's reason");
    let found = detect();
    assert!(found.device.is_none());
    assert_eq!(found.ended.as_deref(), Some("a test's reason"));
    assert_eq!(found.notes, [ended_note("a test's reason")]);
}

/// Linux, golden packet 7: through hp-omen-linux-module's files, one per zone, only
/// those that change; the colours found go back at stop.
#[test]
fn linux_golden_packet_7_through_the_modules_files() {
    let dir = folder("device", ["0000FF\n", "0000FF\n", "0000FF\n", "0000FF\n"]);
    let clock = FakeClock::new();
    let look_files = |maker, dir: &std::path::Path, clock: FakeClock| look_files(Arc::default(), maker, dir, clock);
    for maker in [None, Some("LENOVO")] {
        assert!(look_files(maker, &dir, clock.clone()).device.is_none());
    }
    assert!(look_files(Some("HP"), &dir.join("missing"), clock.clone()).device.is_none());
    let found = look_files(Some("HP\n"), &dir, clock.clone());
    assert!(found.notes.is_empty(), "{:?}", found.notes);
    let mut d = found.device.unwrap();
    assert_eq!(d.info().location, dir.display().to_string());
    assert_eq!(d.still_wear(), StillWear::MAY_STORE.costing(4));
    let zone = |z: usize| std::fs::read_to_string(dir.join(format!("zone{z:02}"))).unwrap();
    d.start().unwrap();
    assert_eq!(zone(0), "0000FF\n", "nothing at start");
    // The right zone red: zone00 gets FF0000, the others stay.
    d.write_frame(&[BLUE, BLUE, BLUE, RED]).unwrap();
    assert_eq!([zone(0), zone(1), zone(2), zone(3)], ["FF0000", "0000FF\n", "0000FF\n", "0000FF\n"]);
    d.stop().unwrap();
    assert_eq!(zone(0), "0000FF");
    // Files that don't read as colours: not opened.
    std::fs::write(dir.join("zone02"), "nonsense").unwrap();
    let found = look_files(Some("HP"), &dir, clock.clone());
    assert!(found.device.is_none() && found.notes.len() == 1, "{:?}", found.notes);
    let _ = std::fs::remove_dir_all(&dir);
}

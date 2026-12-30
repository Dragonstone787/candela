//! The extra keys against `docs/protocols/corsair-keyboard-keys.md`: its golden packets
//! (section 13), the tables of section 2, and that nothing is ever written.

use super::extra::{self, Layout, Listener, ReadOnly};
use super::keys::Region;
use super::models::{Kind, Link, MODELS, Older};
use super::tests::{meta, model};
use super::*;
use crate::hid_util::MockIo;
use candela_core::DeviceError;
use candela_core::heard::{HeardKey, HearsKeys};
use std::ffi::CStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const PATH: &CStr = c"events";

fn of(layout: Layout, boards: &[(u8, u16)]) -> Arc<Listener> {
    extra::listener(Some(PATH), layout, boards.iter().copied()).unwrap()
}

/// A report of 64 bytes: `head`, then these bytes at their offsets.
fn report(head: &[u8], at: &[(usize, u8)]) -> Vec<u8> {
    let mut r = vec![0u8; 64];
    r[..head.len()].copy_from_slice(head);
    for &(offset, value) in at {
        r[offset] = value;
    }
    r
}

/// Reads until its replies are used up, then says the device is gone.
struct Ends(MockIo);

impl HidIo for Ends {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.0.write(data)
    }
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.0
            .read_timeout(buf, timeout_ms)
            .map_err(|_| DeviceError::Disconnected)
    }
    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.0.send_feature_report(data)
    }
    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.0.get_feature_report(buf)
    }
}

/// What `listener` tells of `reports`: `+G1`, `-G1`. Nothing may be written meanwhile.
pub(super) fn told(listener: &Listener, reports: &[Vec<u8>]) -> String {
    let io = MockIo::new();
    for r in reports {
        io.push_reply(r.clone());
    }
    let mut out: Vec<String> = Vec::new();
    let mut heard = |key: HeardKey, down: bool| {
        out.push(format!("{}{}", if down { "+" } else { "-" }, key.name()));
    };
    let ended = listener.read(
        &mut ReadOnly(Ends(io.clone())),
        &AtomicBool::new(false),
        &mut heard,
    );
    assert!(matches!(ended, Err(DeviceError::Disconnected)));
    assert!(io.sequence().is_empty() && io.input_requests() == 0);
    out.join(" ")
}

#[test]
fn k1_to_k5_older_boards() {
    let platinum = of(Layout::Older, &[(0, 0x1B2D)]);
    let up = report(&[0x03], &[]);
    // K1, K2.
    let g1 = report(&[0x03], &[(16, 0x01)]);
    assert_eq!(told(&platinum, &[g1, up.clone()]), "+G1 -G1");
    // K3, as far as the board has the keys; Esc and the numbers 49 and 81 are ignored.
    for (byte, value, name) in [
        (16, 0x20, "G6"),
        (9, 0x40, "Profile"),
        (9, 0x80, "Brightness"),
        (13, 0x01, "WinLock"),
    ] {
        let one = report(&[0x03], &[(byte, value)]);
        assert_eq!(
            told(&platinum, &[one, up.clone()]),
            format!("+{name} -{name}")
        );
    }
    for (byte, value) in [(1, 0x01), (7, 0x02), (11, 0x02)] {
        let one = report(&[0x03], &[(byte, value)]);
        assert_eq!(told(&platinum, &[one, up.clone()]), "");
    }
    let k55 = of(Layout::Older, &[(0, 0x1B3D)]);
    let recording = report(&[0x03], &[(17, 0x10)]);
    assert_eq!(told(&k55, &[recording, up]), "+MacroRecord -MacroRecord");
    // K4.
    let two: Vec<_> = [0x01, 0x03, 0x02, 0x00]
        .map(|b| report(&[0x03], &[(16, b)]))
        .into();
    assert_eq!(told(&platinum, &two), "+G1 +G2 -G1 -G2");
    // K5: the standard reports and the answers to reads share the node on Linux.
    for id in [0x01, 0x02, 0x05, 0x0E] {
        let mut other = vec![0xFF; 64];
        other[0] = id;
        assert_eq!(told(&platinum, &[other]), "");
    }
}

#[test]
fn k6_to_k14_newer_boards() {
    let k100 = of(Layout::Short, &[(0, 0x1B7C)]);
    let up = report(&[0x00, 0x02], &[]);
    // K6, K7.
    let g1 = report(&[0x00, 0x02], &[(18, 0x08)]);
    assert_eq!(told(&k100, &[g1, up.clone()]), "+G1 -G1");
    // K8, K9.
    let right = report(&[0x00, 0x05, 0x60, 0x00, 0x01], &[]);
    let left = report(&[0x00, 0x05, 0x60, 0x00, 0xFF, 0xFF, 0xFF, 0xFF], &[]);
    assert_eq!(
        told(&k100, &[right.clone(), left]),
        "+DialRight -DialRight +DialLeft -DialLeft"
    );
    // K10: Left Shift isn't told; the hotkeys ask the system for it.
    let shift_g1 = report(&[0x00, 0x02], &[(15, 0x04), (18, 0x08)]);
    assert_eq!(told(&k100, &[shift_g1, up.clone()]), "+G1 -G1");
    // K11: Fn + F7 is left out, on a board without extra keys there is nobody to ask.
    assert!(extra::listener(Some(PATH), Layout::Short, [(0, 0x1BA0)].into_iter()).is_none());
    let fn_f7 = report(&[0x00, 0x02], &[(10, 0x01), (17, 0x04)]);
    assert_eq!(told(&k100, &[fn_f7, up.clone()]), "");
    // K12.
    for (pid, byte, value, name) in [
        (0x1B6E, 18, 0x10, "G2"),
        (0x1B6E, 18, 0x20, "G3"),
        (0x1B6E, 18, 0x40, "G4"),
        (0x1B6E, 18, 0x80, "G5"),
        (0x1B6E, 19, 0x01, "G6"),
        (0x1BAB, 14, 0x40, "KeyboardMute"),
        (0x1B7C, 19, 0x02, "DialPress"),
        (0x2B10, 19, 0x02, "DialPress"),
        (0x2B14, 18, 0x02, "DialPress"),
        (0x1BFD, 18, 0x02, "DialPress"),
        (0x2B04, 19, 0x08, "DialPress"),
        (0x1B7C, 14, 0x80, "KeyboardVolumeUp"),
        (0x1B6E, 17, 0x80, "MacroRecord"),
        (0x1B7C, 18, 0x01, "Profile"),
        (0x1B7C, 16, 0x04, "WinLock"),
    ] {
        let board = of(Layout::Short, &[(0, pid)]);
        let one = report(&[0x00, 0x02], &[(byte, value)]);
        assert_eq!(
            told(&board, &[one, up.clone()]),
            format!("+{name} -{name}"),
            "{pid:04x}"
        );
    }
    // Page Down, a normal key.
    let page_down = report(&[0x00, 0x02], &[(11, 0x40)]);
    assert_eq!(told(&k100, &[page_down, up.clone()]), "");
    // K13: behind a receiver, slot 1; another slot's keys aren't its own.
    let behind = of(Layout::Short, &[(1, 0x1B6E)]);
    let g1 = |slot: u8| report(&[slot, 0x02], &[(18, 0x08)]);
    let slot_up = report(&[0x01, 0x02], &[]);
    assert_eq!(told(&behind, &[g1(1), slot_up.clone()]), "+G1 -G1");
    assert_eq!(told(&behind, &[g1(2), g1(0), right.clone()]), "");
    // K14.
    for other in [
        &[0x00, 0x01, 0x0F, 0x00, 0xA2, 0x03][..],
        &[0x00, 0x01, 0x10, 0x00, 0x03],
        &[0x00, 0x01, 0x36, 0x00, 0x02],
        &[0x01, 0x09, 0x01],
    ] {
        assert_eq!(told(&behind, &[report(other, &[])]), "");
        assert_eq!(told(&k100, &[report(other, &[])]), "");
    }
    // The slot is gone: its keys are up. Still connected: they stay down.
    let slots = |mask: u8| report(&[0x00, 0x01, 0x36, 0x00, mask], &[]);
    assert_eq!(
        told(&behind, &[g1(1), slots(0x02), slots(0x04), slot_up]),
        "+G1 -G1"
    );
}

#[test]
fn k15_to_k19_boards_with_the_long_head() {
    let vanguard = of(Layout::Long, &[(0, 0x2B0D)]);
    let up = report(&[0x00, 0x00, 0x00, 0x02], &[]);
    // K15, K16; byte 2 means nothing to Candela.
    for session in [0x00, 0x05] {
        let g1 = report(&[0x00, 0x00, session, 0x02], &[(20, 0x08)]);
        assert_eq!(told(&vanguard, &[g1, up.clone()]), "+G1 -G1");
    }
    // K17, K18.
    let right = report(&[0x00, 0x00, 0x00, 0x05, 0x60, 0x00, 0x01], &[]);
    let left = report(
        &[
            0x00, 0x00, 0x00, 0x05, 0x60, 0x00, 0xFF, 0xFF, 0xFF, 0xFF,
        ],
        &[],
    );
    assert_eq!(
        told(&vanguard, &[right, left]),
        "+DialRight -DialRight +DialLeft -DialLeft"
    );
    // K19; Fn isn't told.
    for (byte, value, told_of) in [
        (20, 0x04, "+GameMode -GameMode"),
        (20, 0x02, "+DialPress -DialPress"),
        (21, 0x01, "+StreamDeck -StreamDeck"),
        (19, 0x04, ""),
    ] {
        let one = report(&[0x00, 0x00, 0x00, 0x02], &[(byte, value)]);
        assert_eq!(told(&vanguard, &[one, up.clone()]), told_of);
    }
}

#[test]
fn reports_that_say_nothing_are_passed_over() {
    let k100 = of(Layout::Short, &[(0, 0x1B7C)]);
    let g1 = report(&[0x00, 0x02], &[(18, 0x08)]);
    // Too short to have every key, and empty: G1 stays down until the end, which tells
    // it as released.
    let short = vec![0x00, 0x02, 0x00, 0x00];
    assert_eq!(told(&k100, &[g1, short, vec![], vec![0x00]]), "+G1 -G1");
    // Another property that is turned, one step short of its bytes, and none at all.
    for turned in [
        &[0x00, 0x05, 0x61, 0x00, 0x01][..],
        &[0x00, 0x05, 0x60, 0x01, 0x01],
        &[0x00, 0x05, 0x60, 0x00, 0x00],
    ] {
        assert_eq!(told(&k100, &[report(turned, &[])]), "");
    }
    assert_eq!(told(&k100, &[vec![0x00, 0x05, 0x60, 0x00, 0x01]]), "");
    // Several notches in one report are that many; an absurd number isn't believed.
    let steps = |n: i32| {
        let mut head = vec![0x00, 0x05, 0x60, 0x00];
        head.extend(n.to_le_bytes());
        report(&head, &[])
    };
    assert_eq!(told(&k100, &[steps(-3)]).matches("+DialLeft").count(), 3);
    assert_eq!(
        told(&k100, &[steps(i32::MIN)]).matches("+DialLeft").count(),
        24
    );
    // A board without a dial has no turns.
    let k57 = of(Layout::Short, &[(0, 0x1B6E)]);
    assert_eq!(told(&k57, &[steps(1)]), "");
}

#[test]
fn listening_ends_when_told_to() {
    let k100 = of(Layout::Short, &[(0, 0x1B7C)]);
    let io = MockIo::new();
    io.push_reply(report(&[0x00, 0x02], &[(18, 0x08)]));
    let stop = AtomicBool::new(false);
    let mut heard = Vec::new();
    // The first press sets it; what was read until then is told to its end.
    let ended = k100.read(&mut ReadOnly(io.clone()), &stop, &mut |key, down| {
        heard.push((key.name(), down));
        stop.store(true, Ordering::Relaxed);
    });
    assert!(ended.is_ok());
    assert_eq!(heard, [("G1", true), ("G1", false)]);
}

#[test]
fn the_tables_are_the_papers() {
    let names = |pid: u16, layout: Layout| -> String {
        extra::listener(Some(PATH), layout, [(0, pid)].into_iter())
            .map(|l| l.keys().iter().map(|k| k.name()).collect::<Vec<_>>())
            .unwrap_or_default()
            .join(" ")
    };
    let media = "KeyboardPrevious KeyboardPlay KeyboardNext KeyboardStop KeyboardMute \
                 KeyboardVolumeDown KeyboardVolumeUp";
    let g6 = "G1 G2 G3 G4 G5 G6";
    let dial = "DialLeft DialRight";
    // 2.3, only the +S boards.
    for (pid, keys) in [
        (0x1B3D, format!("{g6} MacroRecord Brightness WinLock")),
        (0x1B4F, "Brightness WinLock".into()),
        (0x1B38, "Brightness WinLock".into()),
        (0x1B49, "Profile Brightness WinLock".into()),
        (0x1B2D, format!("{g6} Profile Brightness WinLock")),
        (0x1B48, "Profile Brightness WinLock".into()),
    ] {
        assert_eq!(names(pid, Layout::Older), keys, "{pid:04x}");
    }
    // 2.4 and 2.5.
    for (pid, keys) in [
        (0x1BA4, format!("{g6} MacroRecord Brightness WinLock {media}")),
        (0x1BB3, format!("Profile Brightness WinLock {media}")),
        (0x1B89, format!("{g6} Profile Brightness WinLock {media}")),
        (0x1B7C, format!("{g6} Profile WinLock DialPress {media} {dial}")),
        (
            0x1BAB,
            "G1 G2 G3 G4 Profile Brightness WinLock KeyboardPrevious KeyboardPlay KeyboardNext \
             KeyboardMute KeyboardVolumeDown KeyboardVolumeUp"
                .into(),
        ),
        (0x1BFD, format!("DialPress KeyboardPlay {dial}")),
        (0x2B14, format!("DialPress KeyboardPlay GameMode {dial}")),
        (0x2B10, format!("DialPress {dial}")),
        (0x1BD7, "Logo".into()),
        (0x2B0D, format!("G1 G2 G3 G4 G5 GameMode StreamDeck DialPress {dial}")),
        (0x2B04, format!("DialPress {dial}")),
        (0x2B0C, "Copilot".into()),
        // None of their own but Fn.
        (0x1BA0, String::new()),
        (0x1BAF, String::new()),
        (0x1BB6, String::new()),
        (0x2B31, String::new()),
    ] {
        assert_eq!(names(pid, Layout::Short), keys, "{pid:04x}");
    }
    // Every id with keys is a keyboard of the model table, and an older one only with +S.
    for pid in 0..=u16::MAX {
        if names(pid, Layout::Short).is_empty() {
            continue;
        }
        let m = models::find(pid).unwrap_or_else(|| panic!("no model {pid:04x}"));
        assert_eq!(m.kind, Kind::Keyboard, "{pid:04x}");
        assert!(m.special || !matches!(m.link, Link::Older { .. }), "{pid:04x}");
    }
    for m in MODELS.iter().filter(|m| m.special) {
        assert!(!names(m.pid, Layout::Older).is_empty(), "{}", m.name);
    }
}

#[test]
fn only_a_board_that_reports_its_keys_offers_them() {
    let hears = |pid: u16, path: Option<&CStr>| {
        let m = model(pid);
        let Link::Older { variant, .. } = m.link else {
            panic!("{}", m.name)
        };
        let io = MockIo::new();
        // Which keyboard it is doesn't matter here: the answer of one with C0.
        let mut id = vec![0u8; 64];
        id[..10].copy_from_slice(&[0x0E, 0x01, 0, 0, 1, 1, 0, 1, 0x05, 0x02]);
        id[20] = 0xC0;
        io.push_reply(id);
        let made = older::OlderDevice::connect(
            io,
            m,
            variant,
            m.lights,
            meta(),
            Timing::ZERO,
            Clock::default(),
        );
        let (mut dev, _) = made.unwrap();
        dev.hear_keys(pid, path);
        candela_core::Device::hears_keys(&dev).map(|h| h.keys().len())
    };
    // The K95 RGB Platinum; without its events' collection the lighting goes on alone.
    assert_eq!(hears(0x1B2D, Some(PATH)), Some(9));
    assert_eq!(hears(0x1B2D, None), None);
    // Not +S: it reports nothing, whatever keys it has (7.3).
    assert_eq!(hears(0x1B11, Some(PATH)), None);
    assert!(matches!(model(0x1B11).link, Link::Older { variant: Older::Nine, .. }));
}

/// Many newer boards share one list of lights, so what is drawn beside the standard keys
/// follows the tables of section 2, not the lights.
#[test]
fn every_board_is_drawn_with_the_keys_it_has() {
    use candela_core::keys::{Side, Size, board_of};
    let drawn = |pid: u16| {
        let m = model(pid);
        let layout = if matches!(m.link, Link::Older { .. }) { Layout::Older } else { Layout::Short };
        let lamps = Lamps::of(m.lights, Region::Ansi, "Keys").unwrap();
        let board = board_of(&[lamps.zone], Some(&*of(layout, &[(0, pid)]))).unwrap();
        let on = |side: Side| {
            let names = board.extras.iter().filter(|e| e.side == side).map(|e| match e.key {
                Some(_) => e.name.clone(),
                None => format!("({})", e.name),
            });
            names.collect::<Vec<_>>().join(" ")
        };
        (board.size, on(Side::Left), on(Side::TopRight))
    };
    let is = |size: Size, left: &str, right: &str| (size, left.to_string(), right.to_string());
    const G6: &str = "G1 G2 G3 G4 G5 G6";
    let media = "Stop Mute Volume down Volume up";
    // Its media keys go to the system alone; the volume roller has no light.
    assert_eq!(drawn(0x1B2D), is(Size::Full, G6, "Profile Brightness Win lock (Mute) (Stop) (Previous) (Play) (Next)"));
    // Lit in three zones, and in five.
    assert_eq!(drawn(0x1B3D), is(Size::Full, G6, "MacroRecord Brightness WinLock"));
    assert_eq!(drawn(0x1BA4).0, Size::Full);
    // No G keys, though the list of lights has them.
    assert_eq!(drawn(0x1B73), is(Size::Tenkeyless, "", &format!("Profile Brightness Win lock Previous Play Next {media}")));
    assert_eq!(drawn(0x1B7C), is(Size::Full, G6, &format!("Profile Win lock Dial Previous Play Next {media}")));
    // The dial has the volume, and the rest is on the Fn layer.
    assert_eq!(drawn(0x2B14), is(Size::Tenkeyless, "", "Dial KeyboardPlay GameMode"));
    assert_eq!(drawn(0x2B10), is(Size::SeventyFive, "", "Dial"));
    assert_eq!(drawn(0x1BD7), is(Size::SixtyFive, "", "Logo"));
    assert_eq!(drawn(0x2B0D).1, "G1 G2 G3 G4 G5");
}

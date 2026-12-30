//! The exports called as a game calls them, and the datagrams they send read back
//! from a socket of the test's own. The SDK is one for the process, so the tests
//! take turns.

use std::collections::HashMap;
use std::ffi::CStr;
use std::io::ErrorKind;
use std::net::UdpSocket;
use std::ptr;
use std::sync::MutexGuard;
use std::time::Duration;

use super::*;
use crate::keys::{BITMAP_CELLS, CELLS, KEYS, by_name};
use crate::wire::{Device, EffectKind, Message};

const BLACK: Rgb = [0; 3];
const RED: Rgb = [255, 0, 0];
const GREEN: Rgb = [0, 255, 0];
const BLUE: Rgb = [0, 0, 255];
/// Logitech's key names.
const W: i32 = 0x11;
const A: i32 = 0x1E;
const PAUSE: i32 = 0x145;

/// A message as the service gets it.
#[derive(Clone, Debug, PartialEq)]
enum Got {
    Hello(String),
    Bye,
    /// Rows, columns, colours.
    Frame(Device, u8, u8, Vec<Rgb>),
    /// Kind, interval, duration, cells.
    Effect(Device, EffectKind, u32, u32, Vec<[u8; 7]>),
    Stop(Device, Vec<u8>),
    StopAll,
}

struct Service {
    socket: UdpSocket,
    _turn: MutexGuard<'static, ()>,
}

impl Service {
    /// The service's end, with the library as a game finds it.
    fn new() -> Self {
        static TURN: Mutex<()> = Mutex::new(());
        let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        LogiLedShutdown();
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        send::set_test_port(socket.local_addr().unwrap().port());
        Service { socket, _turn: turn }
    }

    /// The same, initialised.
    fn started() -> Self {
        let service = Self::new();
        assert_eq!(LogiLedInit(), 1);
        assert_eq!(service.got(), [Got::Hello(String::new())]);
        service
    }

    /// Everything sent since the last look.
    fn got(&self) -> Vec<Got> {
        let mut all = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = match self.socket.recv(&mut buf) {
                Ok(n) => n,
                Err(e) => {
                    assert!(matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut), "{e}");
                    return all;
                }
            };
            let (library, pid, msg) = wire::decode(&buf[..n]).expect("a valid message");
            assert_eq!((library, pid), (wire::Library::Logitech, std::process::id()));
            all.push(match msg {
                Message::Hello { title, exe } => {
                    assert!(!exe.is_empty());
                    Got::Hello(title.into())
                }
                Message::Bye => Got::Bye,
                Message::Frame { device, rows, cols, rgb } => Got::Frame(device, rows, cols, rgb.as_chunks().0.to_vec()),
                Message::Effect { device, kind, interval_ms, duration_ms, cells, .. } => {
                    Got::Effect(device, kind, interval_ms, duration_ms, cells.as_chunks().0.to_vec())
                }
                Message::Stop { device, cells, .. } => Got::Stop(device, cells.to_vec()),
                Message::StopAll => Got::StopAll,
                other => panic!("the Logitech library sends no {other:?}"),
            });
        }
    }

    /// The new colours of each device.
    fn frames(&self) -> HashMap<Device, Vec<Rgb>> {
        self.got()
            .into_iter()
            .filter_map(|g| match g {
                Got::Frame(device, _, _, rgb) => Some((device, rgb)),
                Got::Hello(_) => None,
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    }

    /// The keyboard's new colours, which are the only news.
    fn keyboard(&self) -> Vec<Rgb> {
        let mut frames = self.frames();
        let kb = frames.remove(&Device::Keyboard).expect("a keyboard frame");
        assert!(frames.is_empty(), "{frames:?}");
        kb
    }
}

fn cell(key: i32) -> usize {
    by_name(key).unwrap()
}

/// Whether every key but `except` (and those a bitmap can't reach) shows `c`.
fn rest_is(kb: &[Rgb], c: Rgb, except: &[i32]) -> bool {
    KEYS.iter().filter(|k| (k.bitmap as usize) < BITMAP_CELLS && !except.contains(&k.name)).all(|k| kb[k.cell as usize] == c)
}

fn bitmap(bgra: [u8; 4]) -> Vec<u8> {
    bgra.repeat(BITMAP_CELLS)
}

fn set_bitmap(bytes: &[u8]) -> Bool {
    assert_eq!(bytes.len(), 504);
    // SAFETY: 504 bytes.
    unsafe { LogiLedSetLightingFromBitmap(bytes.as_ptr()) }
}

#[test]
fn the_sequence_of_the_description() {
    // 1.
    let service = Service::new();
    assert_eq!(LogiLedSetLighting(100, 0, 0), 0);
    assert_eq!(service.got(), []);
    // 2., 3.
    assert_eq!(LogiLedInit(), 1);
    assert_eq!(LogiLedSetLighting(0, 0, 100), 1);
    let frames = service.frames();
    assert_eq!(frames.len(), 6);
    assert_eq!(frames[&Device::Keyboard], vec![BLUE; CELLS]);
    for d in &Device::ALL[1..] {
        assert_eq!(frames[d], [BLUE], "{d:?}");
    }
    // 4.
    assert_eq!(LogiLedSetTargetDevice(4), 1);
    assert_eq!(LogiLedSetLightingForKeyWithKeyName(W, 100, 0, 0), 1);
    let kb = service.keyboard();
    assert!(kb[cell(W)] == RED && rest_is(&kb, BLUE, &[W]));
    // 5.
    LogiLedSaveCurrentLighting();
    LogiLedSetLighting(0, 100, 0);
    assert!(rest_is(&service.keyboard(), GREEN, &[]));
    assert_eq!(LogiLedRestoreLighting(), 1);
    assert_eq!(service.keyboard(), kb);
    // 6.
    let green = bitmap([0, 255, 0, 255]);
    // SAFETY: one key name, then none.
    unsafe {
        assert_eq!(LogiLedExcludeKeysFromBitmap(&W, 1), 1);
        assert_eq!(set_bitmap(&green), 1);
        let kb = service.keyboard();
        assert!(kb[cell(W)] == RED && rest_is(&kb, GREEN, &[W]));
        assert_eq!(LogiLedExcludeKeysFromBitmap(ptr::null(), 0), 1);
    }
    set_bitmap(&green);
    assert!(rest_is(&service.keyboard(), GREEN, &[]));
    // 7.
    assert_eq!(set_bitmap(&bitmap([255, 255, 255, 0])), 1);
    assert_eq!(service.got(), []);
    // 8.
    assert_eq!((LogiLedSetTargetDevice(0), LogiLedSetTargetDevice(8)), (1, 1), "accepted, the mask stays 4");
    // 9.
    assert_eq!(LogiLedSetLightingForTargetZone(3, 1, 100, 0, 0), 1);
    assert_eq!(service.got(), []);
    LogiLedSetTargetDevice(7);
    assert_eq!(LogiLedSetLightingForTargetZone(3, 1, 100, 0, 0), 1);
    let mouse = &service.frames()[&Device::Mouse];
    assert_eq!((mouse.len(), mouse[7 * 7 + 3]), (63, RED));
    assert_eq!(mouse.iter().filter(|c| **c == BLUE).count(), 62);
    // 10.
    LogiLedShutdown();
    assert_eq!(LogiLedSetLighting(100, 0, 0), 0);
    assert_eq!(service.got(), [Got::Bye]);
    assert_eq!(LogiLedInit(), 1);
    assert_eq!(LogiLedSetLightingForKeyWithKeyName(W, 100, 0, 0), 1, "the mask reaches keys again");
    let kb = service.keyboard();
    assert!(kb[cell(W)] == RED && rest_is(&kb, BLACK, &[W]), "nothing else is set");
}

#[test]
fn reports_logitechs_version_which_the_file_has_too() {
    let _service = Service::new();
    let (mut a, mut b, mut c) = (0, 0, 0);
    // SAFETY: valid pointers, then a null one.
    unsafe {
        assert_eq!((LogiLedGetSdkVersion(&mut a, &mut b, &mut c), [a, b, c]), (1, SDK_VERSION));
        assert_eq!(LogiLedGetSdkVersion(&mut a, ptr::null_mut(), &mut c), 0);
    }
    let file = format!("\"{},{},{},0\"", SDK_VERSION[0], SDK_VERSION[1], SDK_VERSION[2]);
    assert!(include_str!("../build.rs").contains(&file));
}

#[test]
fn the_games_name_comes_with_hello_and_starting_again_starts_afresh() {
    let service = Service::new();
    // SAFETY: a NUL-terminated name, then none.
    unsafe { assert_eq!(LogiLedInitWithName(c"Some Game".as_ptr()), 1) };
    assert_eq!(service.got(), [Got::Hello("Some Game".into())]);
    LogiLedSetLighting(100, 0, 0);
    assert_eq!(service.frames().len(), 6);
    // SAFETY: as above.
    unsafe { assert_eq!(LogiLedInitWithName(ptr::null()), 1) };
    assert_eq!(service.got(), [Got::Bye, Got::Hello("Some Game".into())], "the first name stays");
    LogiLedSetLightingForKeyWithKeyName(A, 0, 0, 100);
    let kb = service.keyboard();
    assert!(kb[cell(A)] == BLUE && rest_is(&kb, BLACK, &[A]));
}

#[test]
fn percentages_are_clamped_and_unchanged_lighting_is_not_sent_again() {
    let service = Service::started();
    LogiLedSetLighting(-5, 50, 400);
    assert_eq!(service.frames()[&Device::Mouse], [[0, 127, 255]]);
    LogiLedSetLighting(-5, 50, 400);
    assert_eq!(service.got(), []);
}

#[test]
fn the_mask_tells_keyboards_from_the_rest() {
    let service = Service::started();
    LogiLedSetTargetDevice(1);
    LogiLedSetLighting(100, 0, 0);
    // Without keys of its own the keyboard shows the plain colour.
    let frames = service.frames();
    assert_eq!((frames.len(), &frames[&Device::Keyboard]), (6, &vec![RED]));
    // Per-key calls and bitmaps do nothing for it.
    assert_eq!(LogiLedSetLightingForKeyWithKeyName(W, 0, 100, 0), 1);
    assert_eq!(set_bitmap(&bitmap([255; 4])), 1);
    assert_eq!(LogiLedFlashSingleKey(W, 100, 0, 0, 1000, 100), 1);
    assert_eq!(service.got(), []);
}

#[test]
fn keys_by_every_kind_of_code() {
    let service = Service::started();
    assert_eq!(LogiLedSetLightingForKeyWithScanCode(0x1F, 100, 0, 0), 1);
    assert_eq!(service.keyboard()[cell(0x1F)], RED);
    LogiLedSetLightingForKeyWithScanCode(0xC5, 100, 0, 0);
    assert_eq!(service.keyboard()[cell(PAUSE)], RED);
    LogiLedSetLightingForKeyWithHidCode(0x04, 0, 100, 0);
    assert_eq!(service.keyboard()[cell(A)], GREEN);
    assert_eq!(LogiLedSetLightingForKeyWithQuartzCode(0, 100, 100, 100), 1);
    // Unknown ones do nothing, and succeed.
    for f in [LogiLedSetLightingForKeyWithKeyName, LogiLedSetLightingForKeyWithScanCode, LogiLedSetLightingForKeyWithHidCode]
    {
        for code in [-1, 0x7FFF, i32::MIN] {
            assert_eq!(f(code, 100, 100, 100), 1);
        }
    }
    assert_eq!(service.got(), []);
}

#[test]
fn one_key_is_saved_and_restored() {
    let service = Service::started();
    LogiLedSetLightingForKeyWithKeyName(W, 100, 0, 0);
    assert_eq!(LogiLedSaveLightingForKey(W), 1);
    LogiLedSetLighting(0, 0, 100);
    service.got();
    assert_eq!(LogiLedRestoreLightingForKey(W), 1);
    let kb = service.keyboard();
    assert!(kb[cell(W)] == RED && rest_is(&kb, BLUE, &[W]));
    // Never saved, or no key: nothing.
    assert_eq!((LogiLedRestoreLightingForKey(A), LogiLedRestoreLightingForKey(-1), LogiLedSaveLightingForKey(-1)), (1, 1, 1));
    assert_eq!(service.got(), []);
}

#[test]
fn restoring_with_nothing_saved_gives_the_lighting_back() {
    let service = Service::started();
    LogiLedSetLighting(100, 0, 0);
    service.got();
    LogiLedRestoreLighting();
    let got = service.got();
    assert_eq!(got.len(), 6);
    assert!(got.iter().all(|g| matches!(g, Got::Frame(_, 0, 0, _))), "{got:?}");
}

#[test]
fn a_bitmaps_cells_are_its_keys_and_alpha_scales_them() {
    let service = Service::started();
    let mut bytes = bitmap([0; 4]);
    // Escape blue; Enter red at half alpha; the last cell has no key.
    bytes[0..4].copy_from_slice(&[255, 0, 0, 255]);
    bytes[304..308].copy_from_slice(&[0, 0, 255, 128]);
    bytes[500..504].copy_from_slice(&[255; 4]);
    set_bitmap(&bytes);
    let kb = service.keyboard();
    let (esc, enter) = (0x01, 0x1C);
    assert_eq!((kb[cell(esc)], kb[cell(enter)]), (BLUE, [128, 0, 0]));
    assert!(rest_is(&kb, BLACK, &[esc, enter]));
    // SAFETY: null is allowed.
    assert_eq!(unsafe { LogiLedSetLightingFromBitmap(ptr::null()) }, 1);
    assert_eq!(service.got(), []);
}

#[test]
fn zones_light_their_part() {
    let service = Service::started();
    LogiLedSetTargetDevice(2);
    LogiLedSetLightingForTargetZone(0, 0, 0, 0, 100);
    LogiLedSetLightingForTargetZone(0, 1, 100, 0, 0);
    LogiLedSetLightingForTargetZone(0, 5, 0, 100, 0);
    let kb = service.keyboard();
    assert_eq!((kb[0], kb[10], kb[21]), (RED, BLUE, GREEN));
    LogiLedSetLightingForTargetZone(8, 0, 100, 0, 0);
    assert_eq!(service.frames()[&Device::Headset], [RED, BLACK, BLACK, BLACK, BLACK]);
    LogiLedSetLightingForTargetZone(4, 0, 100, 0, 0);
    assert_eq!(service.frames()[&Device::Mousepad], [RED]);
    LogiLedSetLightingForTargetZone(0x0E, 0, 100, 0, 0);
    LogiLedSetLightingForTargetZone(0x0E, 3, 0, 0, 100);
    assert_eq!(service.frames()[&Device::ChromaLink], [[127, 0, 127], RED, BLACK, BLACK, BLUE]);
    for (device, zone) in [(0, 6), (3, 9), (8, -1), (4, 1), (99, 0), (-1, 0)] {
        assert_eq!(LogiLedSetLightingForTargetZone(device, zone, 100, 100, 100), 1);
    }
    assert_eq!(service.got(), []);
}

#[test]
fn effects_go_to_the_service_which_plays_them() {
    let service = Service::started();
    assert_eq!(LogiLedFlashLighting(100, 0, 0, 3000, 200), 1);
    let got = service.got();
    assert_eq!(got.len(), 6);
    let red_black = [1, 255, 0, 0, 0, 0, 0];
    assert_eq!(got[0], Got::Effect(Device::Keyboard, EffectKind::Flash, 200, 3000, vec![red_black]));
    // A pulse's interval is there and back; too short a one is made longer.
    LogiLedPulseLighting(100, 0, 0, 0, 1000);
    let black_red = [1, 0, 0, 0, 255, 0, 0];
    assert_eq!(service.got()[1], Got::Effect(Device::Mouse, EffectKind::Pulse, 500, 0, vec![black_red]));
    LogiLedFlashLighting(100, 0, 0, -1, 0);
    assert_eq!(service.got()[1], Got::Effect(Device::Mouse, EffectKind::Flash, 50, 0, vec![red_black]));
    assert_eq!(LogiLedStopEffects(), 1);
    assert_eq!(service.got(), [Got::StopAll]);

    // Only the keyboard, only the rest.
    LogiLedSetTargetDevice(4);
    LogiLedFlashLighting(100, 0, 0, 3000, 200);
    assert_eq!(service.got().len(), 1);
    LogiLedSetLightingForKeyWithKeyName(W, 0, 0, 100);
    LogiLedSetTargetDevice(2);
    service.got();
    LogiLedFlashLighting(100, 0, 0, 3000, 200);
    assert_eq!(service.got().len(), 5);
}

#[test]
fn effects_on_one_key() {
    let service = Service::started();
    let one = |got: Vec<Got>| match &got[..] {
        [Got::Effect(Device::Keyboard, kind, interval, duration, cells)] => {
            let lit: Vec<usize> = (0..CELLS).filter(|i| cells[*i][0] == 1).collect();
            assert_eq!(lit, [cell(W)]);
            (*kind, *interval, *duration, cells[cell(W)])
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(LogiLedFlashSingleKey(W, 100, 0, 0, 1000, 100), 1);
    assert_eq!(one(service.got()), (EffectKind::Flash, 100, 1000, [1, 255, 0, 0, 0, 0, 0]));
    assert_eq!(LogiLedPulseSingleKey(W, 100, 0, 0, 0, 0, 100, 800, 0), 1);
    assert_eq!(one(service.got()), (EffectKind::Fade, 800, 800, [1, 255, 0, 0, 0, 0, 255]));
    // A C++ bool is one byte; the rest of the register is anything.
    LogiLedPulseSingleKey(W, 100, 0, 0, 0, 0, 100, 800, 0x7F00_0001);
    assert_eq!(one(service.got()), (EffectKind::Pulse, 800, 0, [1, 255, 0, 0, 0, 0, 255]));
    LogiLedPulseSingleKey(W, 100, 0, 0, 0, 0, 100, 800, 0x7F00_0000);
    assert_eq!(one(service.got()).0, EffectKind::Fade);
    assert_eq!(LogiLedStopEffectsOnKey(W), 1);
    match &service.got()[..] {
        [Got::Stop(Device::Keyboard, cells)] => assert_eq!((cells[cell(W)], cells.iter().sum::<u8>()), (1, 1)),
        other => panic!("{other:?}"),
    }
    // No key.
    assert_eq!((LogiLedFlashSingleKey(-1, 0, 0, 0, 0, 0), LogiLedStopEffectsOnKey(-1)), (1, 1));
    assert_eq!(service.got(), []);
}

#[test]
fn options_keep_the_games_defaults() {
    let _service = Service::started();
    let path = [b'a' as u16, 0];
    let p = path.as_ptr();
    let (mut number, mut yes, mut range) = (0.15, 1u8, 7);
    let (mut a, mut b, mut c, mut d) = (1, 2, 3, 4);
    let mut text = [b'x' as u16, 0];
    let t = text.as_mut_ptr();
    let mut size = 2;
    let null = ptr::null_mut;
    assert_eq!(LogiLedGetConfigOptionNumber(p, &mut number), 1);
    assert_eq!(LogiLedGetConfigOptionBool(p, &mut yes), 1);
    assert_eq!(LogiLedGetConfigOptionColor(p, &mut a, &mut b, &mut c), 1);
    assert_eq!(LogiLedGetConfigOptionRect(p, &mut a, &mut b, &mut c, &mut d), 1);
    assert_eq!(LogiLedGetConfigOptionString(p, t, 2), 1);
    assert_eq!(LogiLedGetConfigOptionKeyInput(p, t, 2), 1);
    assert_eq!(LogiLedGetConfigOptionSelect(p, t, &mut size, p, 2), 1);
    assert_eq!(LogiLedGetConfigOptionRange(p, &mut range, 0, 10), 1);
    assert_eq!(LogiLedSetConfigOptionLabel(p, p), 1);
    assert_eq!(LogiGetConfigOptionNumber(p, &mut number, 0), 1);
    assert_eq!(LogiGetConfigOptionBool(p, &mut yes, 0), 1);
    assert_eq!(LogiGetConfigOptionColor(p, &mut a, &mut b, &mut c, 0), 1);
    assert_eq!(LogiGetConfigOptionRect(p, &mut a, &mut b, &mut c, &mut d, 0), 1);
    assert_eq!(LogiGetConfigOptionKeyInput(p, t, 2, 0), 1);
    assert_eq!(LogiGetConfigOptionSelect(p, t, &mut size, p, 2, 0), 1);
    assert_eq!(LogiGetConfigOptionRange(p, &mut range, 0, 10, 0), 1);
    assert_eq!(LogiSetConfigOptionLabel(p, p, 0), 1);
    assert_eq!((number, yes, range, [a, b, c, d], text, size), (0.15, 1, 7, [1, 2, 3, 4], [b'x' as u16, 0], 2));
    assert_eq!(LogiLedGetConfigOptionNumber(p, null()), 0);
    assert_eq!(LogiLedGetConfigOptionNumber(ptr::null(), &mut number), 0);
    LogiLedShutdown();
    assert_eq!(LogiLedGetConfigOptionNumber(p, &mut number), 0);
}

#[test]
fn a_panic_returns_false_and_the_next_call_works() {
    let service = Service::started();
    assert_eq!(call(|_| panic!("a test panic")), 0);
    assert_eq!(LogiLedSetLighting(100, 0, 0), 1);
    assert_eq!(service.got().len(), 6);
}

#[test]
fn works_from_any_thread() {
    let _service = Service::started();
    std::thread::scope(|s| {
        for i in 0..8 {
            s.spawn(move || {
                for n in 0..100 {
                    assert_eq!(LogiLedSetLightingForKeyWithKeyName(W + i, n, 0, 0), 1);
                    assert_eq!(LogiLedFlashSingleKey(W, n, 0, 0, 100, 100), 1);
                }
            });
        }
    });
}

#[test]
fn carries_its_marker() {
    let p = CandelaLogitechBridge();
    // SAFETY: a NUL-terminated constant.
    let text = unsafe { CStr::from_ptr(p.cast()) };
    assert_eq!(text.to_bytes_with_nul(), wire::Library::Logitech.marker());
}

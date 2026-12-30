//! The exports called as a game calls them, and the datagrams they send read back
//! from a socket of the test's own. The system is one for the process, so the tests
//! take turns.

use std::ffi::CStr;
use std::io::ErrorKind;
use std::net::UdpSocket;
use std::ptr;
use std::sync::MutexGuard;
use std::time::Duration;

use super::*;
use crate::wire::{Device, EffectKind, KEYBOARD_COLS, Message};

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const BLACK3: [u8; 3] = [0; 3];
const ALL: u32 = 0x07FF_FFFF;
const LEFT: u32 = 0x0124_9249;

/// A message as the service gets it.
#[derive(Debug, PartialEq)]
enum Got {
    Hello,
    Bye,
    Frame(Device, Vec<[u8; 3]>),
    /// Kind, interval, cells.
    Effect(Device, EffectKind, u32, Vec<[u8; 7]>),
    Stop(Device, Vec<u8>),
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
        LFX_Release();
        LFX_SetTiming(state::DEFAULT_TEMPO_MS);
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        send::set_test_port(socket.local_addr().unwrap().port());
        Service { socket, _turn: turn }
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
            assert_eq!((library, pid), (wire::Library::LightFx, std::process::id()));
            all.push(match msg {
                Message::Hello { title, exe } => {
                    assert!(title.is_empty() && !exe.is_empty());
                    Got::Hello
                }
                Message::Bye => Got::Bye,
                Message::Frame { device, rgb, .. } => Got::Frame(device, rgb.as_chunks().0.to_vec()),
                Message::Effect { device, kind, interval_ms, duration_ms, cells, .. } => {
                    assert_eq!(duration_ms, 0);
                    Got::Effect(device, kind, interval_ms, cells.as_chunks().0.to_vec())
                }
                Message::Stop { device, cells, .. } => Got::Stop(device, cells.to_vec()),
                other => panic!("the LightFX library sends no {other:?}"),
            });
        }
    }
}

type Sides = [[u8; 3]; 3];

/// The three sides of the keyboard and the mousepad, and the rest.
fn sides(got: &[Got]) -> (Sides, Sides, Vec<[u8; 3]>) {
    let frame = |d: Device| {
        got.iter()
            .find_map(|g| match g {
                Got::Frame(device, rgb) if *device == d => Some(rgb.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {d:?} frame"))
    };
    let (kb, pad) = (frame(Device::Keyboard), frame(Device::Mousepad));
    assert_eq!((kb.len(), pad.len()), (132, 15));
    let others = [Device::Mouse, Device::Headset, Device::Keypad, Device::ChromaLink].iter().flat_map(|d| frame(*d));
    ([kb[0], kb[7], kb[131]], [pad[0], pad[5], pad[14]], others.collect())
}

#[test]
fn structures_have_the_layout_games_use() {
    assert_eq!((size_of::<LfxColor>(), align_of::<LfxColor>()), (4, 1));
    assert_eq!((size_of::<LfxPosition>(), align_of::<LfxPosition>()), (3, 1));
    let c = LfxColor { red: 0x10, green: 0x20, blue: 0x30, brightness: 0xFF };
    // SAFETY: four plain bytes.
    assert_eq!(unsafe { ptr::from_ref(&c).cast::<[u8; 4]>().read() }, [0x10, 0x20, 0x30, 0xFF]);
    assert_eq!(unpack(0xFF10_2030), [0x10, 0x20, 0x30, 0xFF]);
}

#[test]
fn nothing_works_before_an_initialisation() {
    let service = Service::new();
    let mut n = 0u32;
    let mut text = [0 as c_char; 255];
    let mut kind = 0u8;
    let mut color = LfxColor::default();
    let mut at = LfxPosition::default();
    let (p, len) = (text.as_mut_ptr(), 255);
    // SAFETY: valid pointers.
    let results = unsafe {
        [
            LFX_Update(),
            LFX_UpdateDefault(),
            LFX_Reset(),
            LFX_GetNumDevices(&mut n),
            LFX_GetDeviceDescription(0, p, len, &mut kind),
            LFX_GetNumLights(0, &mut n),
            LFX_GetLightDescription(0, 0, p, len),
            LFX_GetLightLocation(0, 0, &mut at),
            LFX_GetLightColor(0, 0, &mut color),
            LFX_SetLightColor(0, 0, &color),
            LFX_Light(ALL, 0),
            LFX_SetLightActionColor(0, 0, 3, &color),
            LFX_SetLightActionColorEx(0, 0, 1, &color, &color),
            LFX_ActionColor(ALL, 3, 0),
            LFX_ActionColorEx(ALL, 1, 0, 0),
        ]
    };
    assert_eq!(results, [LFX_ERROR_NOINIT; 15]);
    assert_eq!(LFX_SetTiming(300), LFX_SUCCESS);
    assert_eq!(LFX_Release(), LFX_SUCCESS);
    assert_eq!(service.got(), []);
}

#[test]
fn describes_one_device_with_27_lights() {
    let service = Service::new();
    assert_eq!((LFX_Initialize(), LFX_Initialize()), (0, 0));
    assert_eq!(service.got(), [Got::Hello]);
    let mut n = 0u32;
    let mut kind = 0u8;
    let mut at = LfxPosition::default();
    let mut text = [0x55 as c_char; 255];
    let p = text.as_mut_ptr();
    // SAFETY: valid pointers.
    unsafe {
        assert_eq!((LFX_GetNumDevices(&mut n), n), (0, 1));
        assert_eq!((LFX_GetDeviceDescription(0, p, 255, &mut kind), kind), (0, 2));
        assert_eq!(CStr::from_ptr(p).to_str(), Ok("Candela"));
        assert_eq!(LFX_GetDeviceDescription(0, p, 1, &mut kind), LFX_ERROR_BUFFSIZE);
        assert_eq!(LFX_GetDeviceDescription(0, p, 7, &mut kind), LFX_ERROR_BUFFSIZE, "no room for the zero");
        assert_eq!(LFX_GetDeviceDescription(0, p, 8, &mut kind), LFX_SUCCESS);
        assert_eq!(LFX_GetDeviceDescription(1, p, 255, &mut kind), LFX_ERROR_NODEVS);
        assert_eq!((LFX_GetNumLights(0, &mut n), n), (0, 27));
        assert_eq!(LFX_GetNumLights(5, &mut n), LFX_ERROR_NODEVS);
        let mut place = |light| (LFX_GetLightLocation(0, light, &mut at), [at.x, at.y, at.z]);
        assert_eq!(place(0), (0, [5, 5, 25]));
        assert_eq!(place(26), (0, [25, 25, 5]));
        assert_eq!(place(27).0, LFX_ERROR_NOLIGHTS);
        let name = |light| {
            assert_eq!(LFX_GetLightDescription(0, light, p, 255), 0);
            CStr::from_ptr(p).to_str().unwrap().to_owned()
        };
        assert_eq!(name(0), "front lower left");
        assert_eq!(name(13), "middle middle centre");
        assert_eq!(name(26), "rear upper right");
        assert_eq!((LFX_GetVersion(p, 255), CStr::from_ptr(p).to_str()), (0, Ok("2.2.0.0")));
        assert_eq!(LFX_GetVersion(p, 2), LFX_ERROR_BUFFSIZE);
    }
}

#[test]
fn colours_show_with_an_update() {
    let service = Service::new();
    LFX_Initialize();
    assert_eq!(LFX_Light(ALL, 0xFFFF_0000), 0);
    assert_eq!(service.got(), [Got::Hello], "nothing shows before the update");
    assert_eq!(LFX_Update(), 0);
    let got = service.got();
    assert_eq!(got.len(), 6);
    assert_eq!(sides(&got), ([RED; 3], [RED; 3], vec![RED; 4]));

    // The left side blue at half brightness.
    LFX_Light(LEFT, 0x8000_00FF);
    LFX_Update();
    let half = [0, 0, 128];
    let mixed = [170, 0, 42];
    assert_eq!(sides(&service.got()), ([half, RED, RED], [half, RED, RED], vec![mixed; 4]));

    // Only bits without a cell.
    assert_eq!(LFX_Light(0x0800_0000, 0xFFFF_FFFF), LFX_ERROR_NOLIGHTS);
    // Nothing new: nothing sent.
    LFX_Update();
    assert_eq!(service.got(), []);

    LFX_Reset();
    assert_eq!(service.got(), []);
    // The other update does what this one does.
    LFX_UpdateDefault();
    assert_eq!(sides(&service.got()), ([BLACK3; 3], [BLACK3; 3], vec![BLACK3; 4]));

    LFX_Release();
    assert_eq!(service.got(), [Got::Bye]);
    assert_eq!(LFX_Update(), LFX_ERROR_NOINIT);
}

#[test]
fn single_lights_keep_the_colour_they_were_given() {
    let service = Service::new();
    LFX_Initialize();
    let color = LfxColor { red: 0x10, green: 0x20, blue: 0x30, brightness: 0xFF };
    let mut back = LfxColor::default();
    // SAFETY: valid pointers.
    unsafe {
        assert_eq!(LFX_SetLightColor(0, 13, &color), 0);
        assert_eq!((LFX_GetLightColor(0, 13, &mut back), back), (0, color));
        assert_eq!(LFX_SetLightColor(1, 13, &color), LFX_ERROR_NODEVS);
        assert_eq!(LFX_SetLightColor(0, 27, &color), LFX_ERROR_NOLIGHTS);
    }
    LFX_Update();
    // Dark lights don't dim the one that is lit.
    let c = [0x10, 0x20, 0x30];
    assert_eq!(sides(&service.got()), ([BLACK3, c, BLACK3], [BLACK3, c, BLACK3], vec![c; 4]));
}

#[test]
fn morphs_and_pulses_become_effects() {
    let service = Service::new();
    LFX_Initialize();
    LFX_SetTiming(500);
    assert_eq!(LFX_ActionColorEx(LEFT, 1, 0xFFFF_0000, 0xFF00_00FF), 0);
    LFX_Update();
    let got = service.got();
    let effect = |got: &[Got], d: Device| {
        got.iter().find_map(|g| match g {
            Got::Effect(device, kind, ms, cells) if *device == d => Some((*kind, *ms, cells.clone())),
            _ => None,
        })
    };
    let (kind, ms, cells) = effect(&got, Device::Keyboard).unwrap();
    assert_eq!((kind, ms), (EffectKind::Fade, 500));
    for (i, cell) in cells.iter().enumerate() {
        let left = i % KEYBOARD_COLS < 7;
        assert_eq!(*cell, if left { [1, 255, 0, 0, 0, 0, 255] } else { [0; 7] }, "cell {i}");
    }
    assert_eq!(effect(&got, Device::Mouse), Some((EffectKind::Fade, 500, vec![[1, 255, 0, 0, 0, 0, 255]])));

    // Every light pulses green; the tempo is clamped.
    LFX_SetTiming(1);
    assert_eq!(LFX_ActionColor(ALL, 2, 0xFF00_FF00), 0);
    LFX_Update();
    let got = service.got();
    let (kind, ms, cells) = effect(&got, Device::Keyboard).unwrap();
    assert_eq!((kind, ms, cells), (EffectKind::Pulse, 50, vec![[1, 0, 255, 0, 0, 0, 0]; 132]));
    assert!(!got.iter().any(|g| matches!(g, Got::Stop(..))));

    // Plain again: the effects end, once.
    LFX_Light(ALL, 0xFFFF_0000);
    LFX_Update();
    let got = service.got();
    assert_eq!(got.iter().filter(|g| matches!(g, Got::Stop(..))).count(), 6);
    assert!(got.contains(&Got::Stop(Device::Mousepad, vec![1; 15])));
    LFX_Light(ALL, 0xFF00_00FF);
    LFX_Update();
    let got = service.got();
    assert_eq!(got.len(), 6, "only frames: {got:?}");
    assert_eq!(sides(&got).0, [BLUE; 3]);
}

#[test]
fn wrong_calls_fail_without_a_crash() {
    let _service = Service::new();
    LFX_Initialize();
    let color = LfxColor::default();
    let (none, null) = (ptr::null_mut(), ptr::null());
    let mut kind = 0u8;
    let mut text = [0 as c_char; 32];
    // SAFETY: null pointers are allowed, the others are valid.
    let results = unsafe {
        [
            LFX_GetNumDevices(ptr::null_mut()),
            LFX_GetDeviceDescription(0, none, 255, &mut kind),
            LFX_GetDeviceDescription(0, text.as_mut_ptr(), 32, ptr::null_mut()),
            LFX_GetNumLights(0, ptr::null_mut()),
            LFX_GetLightDescription(0, 0, none, 255),
            LFX_GetLightLocation(0, 0, ptr::null_mut()),
            LFX_GetLightColor(0, 0, ptr::null_mut()),
            LFX_SetLightColor(0, 0, null),
            LFX_SetLightActionColor(0, 0, 3, null),
            LFX_SetLightActionColorEx(0, 0, 1, &color, null),
            LFX_GetVersion(none, 255),
            // Unknown actions.
            LFX_ActionColor(ALL, 0, 0),
            LFX_ActionColorEx(ALL, 4, 0, 0),
            LFX_SetLightActionColor(0, 0, 9, &color),
        ]
    };
    assert_eq!(results, [LFX_FAILURE; 14]);
}

#[test]
fn a_panic_returns_a_failure_and_the_next_call_works() {
    let _service = Service::new();
    LFX_Initialize();
    assert_eq!(call(|_| panic!("a test panic")), LFX_FAILURE);
    assert_eq!(LFX_Update(), LFX_SUCCESS);
}

#[test]
fn works_from_any_thread() {
    let _service = Service::new();
    LFX_Initialize();
    std::thread::scope(|s| {
        for i in 0..8 {
            s.spawn(move || {
                for n in 0..50 {
                    assert_eq!(LFX_Light(1 << i, 0xFF00_0000 | n), 0);
                    assert_eq!(LFX_Update(), 0);
                }
            });
        }
    });
}

#[test]
fn carries_its_marker() {
    let p = CandelaLightFxBridge();
    // SAFETY: a NUL-terminated constant.
    let text = unsafe { CStr::from_ptr(p.cast()) };
    assert_eq!(text.to_bytes_with_nul(), wire::Library::LightFx.marker());
}

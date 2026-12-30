//! The exports called as a game calls them, with Razer's structures, and the
//! datagrams they send read back from a socket of the test's own.

use std::ffi::{CStr, c_void};
use std::io::ErrorKind;
use std::mem::{offset_of, size_of};
use std::net::UdpSocket;
use std::ptr;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::*;
use crate::effects::Frame;
use crate::razer::*;
use crate::send::Sender;
use crate::store::Store;
use crate::wire::{self, Device, KEY_FLAG, Message};

/// A message as the service gets it.
#[derive(Debug, PartialEq)]
enum Got {
    Hello { title: String, exe: String },
    Bye,
    Frame { device: Device, rows: u8, cols: u8, rgb: Vec<u8> },
    Event(String),
}

fn frame(device: Device, rows: u8, cols: u8, colors: &[u32]) -> Got {
    let mut rgb = Vec::new();
    wire::push_rgb(&mut rgb, colors.iter().copied());
    Got::Frame { device, rows, cols, rgb }
}

fn nothing(device: Device) -> Got {
    Got::Frame { device, rows: 0, cols: 0, rgb: Vec::new() }
}

/// The service's end for this test: what the test's thread sends comes here.
struct Service(UdpSocket);

impl Service {
    fn new() -> Self {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        send::set_test_port(socket.local_addr().unwrap().port());
        Service(socket)
    }

    fn recv(&self) -> Got {
        let mut buf = [0u8; 4096];
        let n = self.0.recv(&mut buf).expect("a message");
        let (library, pid, msg) = wire::decode(&buf[..n]).expect("a valid message");
        assert_eq!(library, wire::Library::Razer);
        assert_eq!(pid, std::process::id());
        match msg {
            Message::Hello { title, exe } => Got::Hello { title: title.into(), exe: exe.into() },
            Message::Bye => Got::Bye,
            Message::Frame { device, rows, cols, rgb } => Got::Frame { device, rows, cols, rgb: rgb.to_vec() },
            Message::Event { name } => Got::Event(name.into()),
            other => panic!("the Chroma library sends no {other:?}"),
        }
    }

    /// The next message other than Hello (which comes before frames every few
    /// seconds, so whether one comes depends on the other tests).
    fn next(&self) -> Got {
        loop {
            match self.recv() {
                Got::Hello { .. } => {}
                got => return got,
            }
        }
    }

    /// Asserts that nothing but Hellos arrives.
    fn quiet(&self) {
        self.0.set_read_timeout(Some(Duration::from_millis(150))).unwrap();
        let mut buf = [0u8; 4096];
        loop {
            match self.0.recv(&mut buf) {
                Ok(n) => {
                    let msg = wire::decode(&buf[..n]).unwrap().2;
                    assert!(matches!(msg, Message::Hello { .. }), "unexpected {msg:?}");
                }
                Err(e) => {
                    assert!(matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut), "{e}");
                    break;
                }
            }
        }
        self.0.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    }
}

/// Held by the tests that keep effects, as `UnInit` forgets all of them.
fn keeping() -> MutexGuard<'static, ()> {
    static KEEPING: Mutex<()> = Mutex::new(());
    KEEPING.lock().unwrap_or_else(PoisonError::into_inner)
}

fn param<T>(p: &T) -> *const c_void {
    ptr::from_ref(p).cast()
}

fn utf16z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Distinct colours, with junk in the top byte (which isn't colour).
fn colors(n: usize) -> Vec<u32> {
    (0..n as u32).map(|i| 0xAB00_0000 | ((i * 0x0001_0307 + 0x0010_2030) & 0x00FF_FFFF)).collect()
}

fn device_id(name: &str) -> Guid {
    DEVICES.iter().find(|d| d.name == name).unwrap().id
}

#[test]
fn structures_have_the_headers_layout() {
    assert_eq!(size_of::<Guid>(), 16);
    assert_eq!(size_of::<AppInfo>(), 3592);
    assert_eq!(offset_of!(AppInfo, supported_device), 3584);
    assert_eq!(size_of::<DeviceInfo>(), 8);
    assert_eq!(size_of::<keyboard::Breathing>(), 12);
    assert_eq!(size_of::<keyboard::Custom>(), 528);
    assert_eq!(size_of::<keyboard::CustomKey>(), 1056);
    assert_eq!(size_of::<keyboard::v2::Custom>(), (192 + 132) * 4);
    assert_eq!(offset_of!(keyboard::v2::Custom, key), 192 * 4);
    assert_eq!(size_of::<keyboard::Static>(), 4);
    assert_eq!(size_of::<mouse::Static>(), 8);
    assert_eq!(size_of::<mouse::Breathing>(), 16);
    assert_eq!(size_of::<mouse::Custom>(), 120);
    assert_eq!(size_of::<mouse::Custom2>(), 252);
    assert_eq!(size_of::<headset::Custom>(), 20);
    assert_eq!(size_of::<mousepad::Custom>(), 60);
    assert_eq!(size_of::<mousepad::Custom2>(), 80);
    assert_eq!(size_of::<keypad::Custom>(), 80);
    assert_eq!(size_of::<chroma_link::Custom>(), 20);
    #[cfg(target_pointer_width = "64")]
    assert_eq!((size_of::<generic::Static>(), offset_of!(generic::Static, color)), (16, 12));
    #[cfg(target_pointer_width = "32")]
    assert_eq!((size_of::<generic::Static>(), offset_of!(generic::Static, color)), (12, 8));
}

#[test]
fn device_ids_match_the_header() {
    assert_eq!(DEVICES.len(), 34);
    for (i, d) in DEVICES.iter().enumerate() {
        assert!(DEVICES[..i].iter().all(|e| e.id != d.id && e.name != d.name), "{} twice", d.name);
        assert_eq!(known_device(&d.id).unwrap().name, d.name);
    }
    let count = |t| DEVICES.iter().filter(|d| d.device_type == t).count();
    let counts = [DEVICE_KEYBOARD, DEVICE_MOUSE, DEVICE_HEADSET, DEVICE_MOUSEPAD, DEVICE_KEYPAD, DEVICE_SYSTEM, DEVICE_SPEAKERS]
        .map(count);
    assert_eq!(counts, [12, 9, 4, 1, 2, 4, 2]);
    // The initialisers of RzChromaSDKDefines.h.
    let header = |data1, data2, data3, data4| Guid { data1, data2, data3, data4 };
    assert_eq!(
        device_id("BLACKWIDOW_CHROMA"),
        header(0x2ea1bb63, 0xca28, 0x428d, [0x9f, 0x06, 0x19, 0x6b, 0x88, 0x33, 0x0b, 0xbb])
    );
    assert_eq!(
        device_id("TARTARUS_CHROMA"),
        header(0xf0545c, 0xe180, 0x4ad1, [0x8e, 0x8a, 0x41, 0x90, 0x61, 0xce, 0x50, 0x5e])
    );
    assert_eq!(
        device_id("CORE_CHROMA"),
        header(0x201203b, 0x62f3, 0x4c50, [0x83, 0xdd, 0x59, 0x8b, 0xab, 0xd2, 0x8, 0xe0])
    );
    assert_eq!(
        device_id("NOMMO_CHROMA_PRO"),
        header(0x3017280b, 0xd7f9, 0x4d7b, [0x93, 0xe, 0x7b, 0x47, 0x18, 0x1b, 0x46, 0xb5])
    );
    assert!(known_device(&Guid::default()).is_none());
}

#[test]
fn keyboard_effects_show_at_once() {
    let service = Service::new();
    let show = |effect, p: *const c_void| unsafe { CreateKeyboardEffect(effect, p, ptr::null_mut()) };

    let st = keyboard::Static { color: 0x0033_2211 };
    assert_eq!(show(keyboard::CHROMA_STATIC, param(&st)), SUCCESS);
    assert_eq!(service.next(), Got::Frame { device: Device::Keyboard, rows: 1, cols: 1, rgb: vec![0x11, 0x22, 0x33] });

    let br = keyboard::Breathing { kind: 1, color1: 0x0000_00FF, color2: 0x00FF_0000 };
    assert_eq!(show(keyboard::CHROMA_BREATHING, param(&br)), SUCCESS);
    assert_eq!(service.next(), frame(Device::Keyboard, 1, 1, &[0xFF]));

    let c = colors(132);
    let mut custom = keyboard::Custom { color: [[0; 22]; 6] };
    custom.color.as_flattened_mut().copy_from_slice(&c);
    assert_eq!(show(keyboard::CHROMA_CUSTOM, param(&custom)), SUCCESS);
    assert_eq!(service.next(), frame(Device::Keyboard, 6, 22, &c));

    // Keys with the flag override the grid; without it they don't.
    let mut ck = keyboard::CustomKey { color: [[0x0000_00FF; 22]; 6], key: [[0; 22]; 6] };
    ck.key[1][2] = KEY_FLAG | 0x0000_FF00;
    ck.key[3][4] = 0x00FF_0000;
    assert_eq!(show(keyboard::CHROMA_CUSTOM_KEY, param(&ck)), SUCCESS);
    let mut want = vec![0x0000_00FF; 132];
    want[22 + 2] = 0x0000_FF00;
    assert_eq!(service.next(), frame(Device::Keyboard, 6, 22, &want));

    // The extended grid: the keys one cell in from its edges.
    let mut v2 = keyboard::v2::Custom { color: [[0x99; 24]; 8], key: [[0; 22]; 6] };
    for (r, row) in v2.color.iter_mut().enumerate().skip(1).take(6) {
        for (c, cell) in row.iter_mut().enumerate().skip(1).take(22) {
            *cell = ((r - 1) * 22 + c - 1) as u32;
        }
    }
    v2.key[5][21] = KEY_FLAG | 0x00AB_CDEF;
    assert_eq!(show(keyboard::CHROMA_CUSTOM2, param(&v2)), SUCCESS);
    let mut want: Vec<u32> = (0..132).collect();
    want[131] = 0x00AB_CDEF;
    assert_eq!(service.next(), frame(Device::Keyboard, 6, 22, &want));

    // "None" and the deprecated effects show nothing, parameters or not.
    for effect in [keyboard::CHROMA_NONE, keyboard::CHROMA_REACTIVE, keyboard::CHROMA_SPECTRUMCYCLING, keyboard::CHROMA_WAVE, keyboard::CHROMA_RESERVED] {
        assert_eq!(show(effect, ptr::null()), SUCCESS);
        assert_eq!(service.next(), nothing(Device::Keyboard));
    }
    service.quiet();
}

#[test]
fn mouse_effects_show_at_once() {
    let service = Service::new();
    let show = |effect, p: *const c_void| unsafe { CreateMouseEffect(effect, p, ptr::null_mut()) };

    // One LED's colour lights the whole mouse.
    let st = mouse::Static { led: 2, color: 0x0012_3456 };
    assert_eq!(show(mouse::CHROMA_STATIC, param(&st)), SUCCESS);
    assert_eq!(service.next(), frame(Device::Mouse, 1, 1, &[0x0012_3456]));
    assert_eq!(show(mouse::CHROMA_BLINKING, param(&st)), SUCCESS);
    assert_eq!(service.next(), frame(Device::Mouse, 1, 1, &[0x0012_3456]));
    let br = mouse::Breathing { led: 0xFFFF, kind: 2, color1: 0x0000_FF00, color2: 0x00FF_0000 };
    assert_eq!(show(mouse::CHROMA_BREATHING, param(&br)), SUCCESS);
    assert_eq!(service.next(), frame(Device::Mouse, 1, 1, &[0x0000_FF00]));

    // The old 30 LEDs land on the 9 × 7 grid; the rest of it is black.
    let mut custom = mouse::Custom { color: [0; 30] };
    for (i, c) in custom.color.iter_mut().enumerate() {
        *c = 0x0001_0000 * i as u32 + 0x0000_0101;
    }
    assert_eq!(show(mouse::CHROMA_CUSTOM, param(&custom)), SUCCESS);
    let mut want = [0u32; 63];
    for led in 0..30 {
        if let Some((r, c)) = wire::mouse_led_cell(led) {
            want[r * 7 + c] = custom.color[led];
        }
    }
    assert_eq!(want[2 * 7 + 3], custom.color[1]); // the scroll wheel
    assert_eq!(want.iter().filter(|&&c| c != 0).count(), 17);
    assert_eq!(service.next(), frame(Device::Mouse, 9, 7, &want));

    let c = colors(63);
    let mut custom2 = mouse::Custom2 { color: [[0; 7]; 9] };
    custom2.color.as_flattened_mut().copy_from_slice(&c);
    assert_eq!(show(mouse::CHROMA_CUSTOM2, param(&custom2)), SUCCESS);
    assert_eq!(service.next(), frame(Device::Mouse, 9, 7, &c));

    for effect in [mouse::CHROMA_NONE, mouse::CHROMA_REACTIVE, mouse::CHROMA_SPECTRUMCYCLING, mouse::CHROMA_WAVE] {
        assert_eq!(show(effect, ptr::null()), SUCCESS);
        assert_eq!(service.next(), nothing(Device::Mouse));
    }
    service.quiet();
}

#[test]
fn other_devices_show_at_once() {
    let service = Service::new();
    let null = ptr::null_mut();
    let c = colors(20);

    let st = headset::Static { color: 0x0000_0080 };
    let hc = headset::Custom { color: c[..5].try_into().unwrap() };
    unsafe {
        assert_eq!(CreateHeadsetEffect(headset::CHROMA_STATIC, param(&st), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::Headset, 1, 1, &[0x80]));
        assert_eq!(CreateHeadsetEffect(headset::CHROMA_BREATHING, param(&st), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::Headset, 1, 1, &[0x80]));
        assert_eq!(CreateHeadsetEffect(headset::CHROMA_CUSTOM, param(&hc), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::Headset, 1, 5, &c[..5]));
        assert_eq!(CreateHeadsetEffect(headset::CHROMA_SPECTRUMCYCLING, ptr::null(), null), SUCCESS);
        assert_eq!(service.next(), nothing(Device::Headset));
    }

    let br = mousepad::Breathing { kind: 1, color1: 0x0000_0001, color2: 2 };
    let mc = mousepad::Custom { color: c[..15].try_into().unwrap() };
    let mc2 = mousepad::Custom2 { color: c[..20].try_into().unwrap() };
    unsafe {
        assert_eq!(CreateMousepadEffect(mousepad::CHROMA_BREATHING, param(&br), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::Mousepad, 1, 1, &[1]));
        assert_eq!(CreateMousepadEffect(mousepad::CHROMA_STATIC, param(&st), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::Mousepad, 1, 1, &[0x80]));
        assert_eq!(CreateMousepadEffect(mousepad::CHROMA_CUSTOM, param(&mc), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::Mousepad, 1, 15, &c[..15]));
        assert_eq!(CreateMousepadEffect(mousepad::CHROMA_CUSTOM2, param(&mc2), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::Mousepad, 1, 20, &c));
        assert_eq!(CreateMousepadEffect(mousepad::CHROMA_WAVE, ptr::null(), null), SUCCESS);
        assert_eq!(service.next(), nothing(Device::Mousepad));
    }

    let mut kc = keypad::Custom { color: [[0; 5]; 4] };
    kc.color.as_flattened_mut().copy_from_slice(&c);
    unsafe {
        assert_eq!(CreateKeypadEffect(keypad::CHROMA_CUSTOM, param(&kc), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::Keypad, 4, 5, &c));
        assert_eq!(CreateKeypadEffect(keypad::CHROMA_BREATHING, param(&br), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::Keypad, 1, 1, &[1]));
        assert_eq!(CreateKeypadEffect(keypad::CHROMA_STATIC, param(&st), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::Keypad, 1, 1, &[0x80]));
        assert_eq!(CreateKeypadEffect(keypad::CHROMA_REACTIVE, ptr::null(), null), SUCCESS);
        assert_eq!(service.next(), nothing(Device::Keypad));
    }

    let lc = chroma_link::Custom { color: c[..5].try_into().unwrap() };
    unsafe {
        assert_eq!(CreateChromaLinkEffect(chroma_link::CHROMA_CUSTOM, param(&lc), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::ChromaLink, 1, 5, &c[..5]));
        assert_eq!(CreateChromaLinkEffect(chroma_link::CHROMA_STATIC, param(&st), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::ChromaLink, 1, 1, &[0x80]));
        assert_eq!(CreateChromaLinkEffect(chroma_link::CHROMA_NONE, ptr::null(), null), SUCCESS);
        assert_eq!(service.next(), nothing(Device::ChromaLink));
    }
    service.quiet();
}

#[test]
fn generic_effects_go_to_the_device_kind() {
    let _keeping = keeping();
    let service = Service::new();
    let st = generic::Static { size: size_of::<generic::Static>(), param: 0, color: 0x0000_FF00 };
    let null = ptr::null_mut();
    unsafe {
        assert_eq!(CreateEffect(device_id("BLACKWIDOW_CHROMA"), generic::CHROMA_STATIC, param(&st), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::Keyboard, 1, 1, &[0x0000_FF00]));
        assert_eq!(CreateEffect(device_id("FIREFLY_CHROMA"), generic::CHROMA_STATIC, param(&st), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::Mousepad, 1, 1, &[0x0000_FF00]));
        // System devices and speakers are Chroma Link lighting.
        assert_eq!(CreateEffect(device_id("CHROMABOX"), generic::CHROMA_STATIC, param(&st), null), SUCCESS);
        assert_eq!(service.next(), frame(Device::ChromaLink, 1, 1, &[0x0000_FF00]));
        assert_eq!(CreateEffect(device_id("NOMMO_CHROMA"), generic::CHROMA_NONE, ptr::null(), null), SUCCESS);
        assert_eq!(service.next(), nothing(Device::ChromaLink));
        assert_eq!(CreateEffect(device_id("NAGA_CHROMA"), generic::CHROMA_NONE, ptr::null(), null), SUCCESS);
        assert_eq!(service.next(), nothing(Device::Mouse));

        // The rest is accepted and shows nothing, now or kept.
        let grid = [[0x00FF_FFFFu32; 30]; 30];
        for effect in [generic::CHROMA_WAVE, generic::CHROMA_CUSTOM, generic::CHROMA_RESERVED] {
            assert_eq!(CreateEffect(device_id("KRAKEN71_CHROMA"), effect, param(&grid), null), SUCCESS);
        }
        let mut id = Guid::default();
        assert_eq!(CreateEffect(device_id("ORNATA_CHROMA"), generic::CHROMA_CUSTOM, param(&grid), &mut id), SUCCESS);
        assert_eq!(SetEffect(id), SUCCESS);
        assert_eq!(DeleteEffect(id), SUCCESS);
        service.quiet();

        let unknown = Guid { data1: 1, ..Guid::default() };
        assert_eq!(CreateEffect(unknown, generic::CHROMA_STATIC, param(&st), null), DEVICE_NOT_CONNECTED);
        assert_eq!(CreateEffect(device_id("HUNTSMAN"), 9, param(&st), null), INVALID_PARAMETER);
        assert_eq!(CreateEffect(device_id("HUNTSMAN"), generic::CHROMA_STATIC, ptr::null(), null), INVALID_PARAMETER);
    }
    service.quiet();
}

#[test]
fn kept_effects_show_until_deleted() {
    let _keeping = keeping();
    let service = Service::new();
    let st = mouse::Static { led: 1, color: 0x0000_00FF };
    let mut id = Guid::default();
    assert_eq!(unsafe { CreateMouseEffect(mouse::CHROMA_STATIC, param(&st), &mut id) }, SUCCESS);
    assert_ne!(id, Guid::default());
    service.quiet(); // kept, not shown

    let custom = keyboard::Custom { color: [[0x0000_FF00; 22]; 6] };
    let mut other = Guid::default();
    assert_eq!(unsafe { CreateKeyboardEffect(keyboard::CHROMA_CUSTOM, param(&custom), &mut other) }, SUCCESS);
    assert_ne!(other, id);

    for _ in 0..2 {
        assert_eq!(SetEffect(id), SUCCESS);
        assert_eq!(service.next(), frame(Device::Mouse, 1, 1, &[0xFF]));
    }
    assert_eq!(SetEffect(other), SUCCESS);
    assert_eq!(service.next(), frame(Device::Keyboard, 6, 22, &[0x0000_FF00; 132]));

    assert_eq!(DeleteEffect(id), SUCCESS);
    assert_eq!(SetEffect(id), NOT_FOUND);
    assert_eq!(DeleteEffect(id), NOT_FOUND);
    assert_eq!(SetEffect(Guid::default()), NOT_FOUND);
    assert_eq!(SetEffect(device_id("BLADE")), NOT_FOUND);
    assert_eq!(DeleteEffect(other), SUCCESS);
    service.quiet();
}

#[test]
fn the_store_keeps_the_newest() {
    assert_eq!(store::CAPACITY, 65536);
    let mut store = Store::new(3);
    let ids: Vec<Guid> = (0..5).map(|_| store.insert(Effect::Ignored)).collect();
    assert_eq!(store.len(), 3);
    assert!(store.get(&ids[0]).is_none() && store.get(&ids[1]).is_none());
    assert!(ids[2..].iter().all(|id| store.get(id).is_some()));
    assert!(store.remove(&ids[3]));
    assert!(!store.remove(&ids[3]));
    store.clear();
    assert!(store.get(&ids[4]).is_none());
    // Ids are new ones even after clear().
    assert!(!ids.contains(&store.insert(Effect::Ignored)));
}

#[test]
fn bad_parameters_are_refused() {
    let service = Service::new();
    let null = ptr::null_mut();
    unsafe {
        assert_eq!(CreateKeyboardEffect(keyboard::CHROMA_CUSTOM, ptr::null(), null), INVALID_PARAMETER);
        assert_eq!(CreateKeyboardEffect(keyboard::CHROMA_STATIC, ptr::null(), null), INVALID_PARAMETER);
        assert_eq!(CreateKeyboardEffect(10, ptr::null(), null), INVALID_PARAMETER);
        assert_eq!(CreateKeyboardEffect(-1, ptr::null(), null), INVALID_PARAMETER);
        assert_eq!(CreateMouseEffect(mouse::CHROMA_CUSTOM2, ptr::null(), null), INVALID_PARAMETER);
        assert_eq!(CreateMouseEffect(9, ptr::null(), null), INVALID_PARAMETER);
        assert_eq!(CreateHeadsetEffect(headset::CHROMA_CUSTOM, ptr::null(), null), INVALID_PARAMETER);
        assert_eq!(CreateHeadsetEffect(5, ptr::null(), null), INVALID_PARAMETER);
        assert_eq!(CreateMousepadEffect(mousepad::CHROMA_CUSTOM2, ptr::null(), null), INVALID_PARAMETER);
        assert_eq!(CreateMousepadEffect(7, ptr::null(), null), INVALID_PARAMETER);
        assert_eq!(CreateKeypadEffect(keypad::CHROMA_BREATHING, ptr::null(), null), INVALID_PARAMETER);
        assert_eq!(CreateKeypadEffect(7, ptr::null(), null), INVALID_PARAMETER);
        assert_eq!(CreateChromaLinkEffect(chroma_link::CHROMA_STATIC, ptr::null(), null), INVALID_PARAMETER);
        assert_eq!(CreateChromaLinkEffect(3, ptr::null(), null), INVALID_PARAMETER);
        // A refused effect gets no id.
        let mut id = Guid::default();
        assert_eq!(CreateKeyboardEffect(keyboard::CHROMA_CUSTOM, ptr::null(), &mut id), INVALID_PARAMETER);
        assert_eq!(id, Guid::default());

        assert_eq!(QueryDevice(device_id("BLADE"), ptr::null_mut()), INVALID_PARAMETER);
        assert_eq!(IsActive(ptr::null_mut()), INVALID_PARAMETER);
        assert_eq!(IsConnected(ptr::null_mut()), INVALID_PARAMETER);
        assert_eq!(SetEventName(ptr::null()), INVALID_PARAMETER);
    }
    service.quiet();
}

#[test]
fn hello_names_the_app() {
    let service = Service::new();
    let exe = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
    let mut info = AppInfo {
        title: [0; 256],
        description: [0; 1024],
        author_name: [0; 256],
        author_contact: [0; 256],
        supported_device: 0x3F,
        category: 1,
    };
    let title = utf16z("Tëst Gäme 🎮");
    info.title[..title.len()].copy_from_slice(&title);
    info.description[..4].copy_from_slice(&utf16z("abc"));
    unsafe {
        assert_eq!(InitSDK(&info), SUCCESS);
        assert_eq!(service.recv(), Got::Hello { title: "Tëst Gäme 🎮".into(), exe: exe.clone() });
        // A title filling the array (no NUL) is cut to what a message carries.
        info.title = [u16::from(b'A'); 256];
        assert_eq!(InitSDK(&info), SUCCESS);
        assert_eq!(service.recv(), Got::Hello { title: "A".repeat(wire::MAX_NAME), exe: exe.clone() });
        assert_eq!(InitSDK(ptr::null()), SUCCESS);
        assert_eq!(service.recv(), Got::Hello { title: String::new(), exe: exe.clone() });
    }
    assert_eq!(Init(), SUCCESS);
    assert_eq!(service.recv(), Got::Hello { title: String::new(), exe });
    service.quiet();
}

#[test]
fn uninit_says_bye_and_forgets_the_effects() {
    let _keeping = keeping();
    let service = Service::new();
    let st = headset::Static { color: 0x0000_00FF };
    let mut id = Guid::default();
    assert_eq!(unsafe { CreateHeadsetEffect(headset::CHROMA_STATIC, param(&st), &mut id) }, SUCCESS);
    assert_eq!(UnInit(), SUCCESS);
    assert_eq!(service.next(), Got::Bye);
    assert_eq!(SetEffect(id), NOT_FOUND);
    // The library still works without Init (hello_repeats_while_frames_flow: with a
    // Hello first).
    assert_eq!(unsafe { CreateHeadsetEffect(headset::CHROMA_STATIC, param(&st), ptr::null_mut()) }, SUCCESS);
    assert_eq!(service.next(), frame(Device::Headset, 1, 1, &[0xFF]));
    service.quiet();
}

#[test]
fn hello_repeats_while_frames_flow() {
    let service = Service::new();
    let mut sender = Sender::new();
    let f = Frame { device: Device::Keypad, rows: 1, cols: 1, rgb: Box::new([1, 2, 3]) };
    let sent = Got::Frame { device: Device::Keypad, rows: 1, cols: 1, rgb: vec![1, 2, 3] };
    let hello = || matches!(service.recv(), Got::Hello { .. });
    let t0 = Instant::now();
    sender.frame(&f, t0);
    assert!(hello());
    assert_eq!(service.recv(), sent);
    sender.frame(&f, t0 + Duration::from_secs(1));
    assert_eq!(service.recv(), sent);
    sender.event("Hit", t0 + Duration::from_secs(2));
    assert_eq!(service.recv(), Got::Event("Hit".into()));
    sender.frame(&f, t0 + Duration::from_secs(3));
    assert!(hello());
    assert_eq!(service.recv(), sent);
    sender.bye();
    assert_eq!(service.recv(), Got::Bye);
    sender.frame(&f, t0 + Duration::from_millis(3500));
    assert!(hello());
    assert_eq!(service.recv(), sent);
    service.quiet();
}

#[test]
fn events_and_device_queries() {
    let service = Service::new();
    unsafe {
        let name = utf16z("Boom 💥");
        assert_eq!(SetEventName(name.as_ptr()), SUCCESS);
        assert_eq!(service.next(), Got::Event("Boom 💥".into()));
        let long = utf16z(&"x".repeat(300));
        assert_eq!(SetEventName(long.as_ptr()), SUCCESS);
        assert_eq!(service.next(), Got::Event("x".repeat(wire::MAX_NAME)));

        let mut info = DeviceInfo::default();
        for (name, device_type) in [("TARTARUS_CHROMA", DEVICE_KEYPAD), ("CORE_CHROMA", DEVICE_SYSTEM), ("NOMMO_CHROMA", DEVICE_SPEAKERS)] {
            assert_eq!(QueryDevice(device_id(name), &mut info), SUCCESS);
            assert_eq!(info, DeviceInfo { device_type, connected: 1 });
        }
        let unknown = Guid { data4: [1; 8], ..Guid::default() };
        assert_eq!(QueryDevice(unknown, &mut info), DEVICE_NOT_CONNECTED);

        let mut active = 0;
        assert_eq!(IsActive(&mut active), SUCCESS);
        assert_eq!(active, 1);
        let mut info = DeviceInfo { device_type: DEVICE_MOUSEPAD, connected: 0 };
        assert_eq!(IsConnected(&mut info), SUCCESS);
        assert_eq!(info, DeviceInfo { device_type: DEVICE_MOUSEPAD, connected: 1 });
    }
    assert_eq!(RegisterEventNotification(ptr::null_mut()), SUCCESS);
    assert_eq!(UnregisterEventNotification(), SUCCESS);
    service.quiet();
}

#[test]
fn the_marker_is_exported() {
    let marker = unsafe { CStr::from_ptr(CandelaChromaBridge().cast()) };
    assert_eq!(marker.to_bytes_with_nul(), wire::MARKER);
}

#[test]
fn panics_become_failed() {
    assert_eq!(guard(|| panic!("a bug")), FAILED);
    assert_eq!(FAILED as u32, 2_147_500_037);
}

//! The Kraken headsets' own formats against `docs/protocols/razer-2.md`: the golden
//! packets G6 to G9 byte for byte, the allow-lists (sections 6.3, 6.4 and 11), the
//! sequences (sections 7.3 and 7.4) and the memory format's limits (section 8).
//! [`Headphones`] is a scripted headset on [`MockIo`] that checks every report
//! against its format's allow-list.

use super::kraken::{
    ANSWER_LEN, EFFECT_STATIC, Group, Kraken, LIVE_COLOUR, MEMORY_LEN, READ_EEPROM, READ_RAM,
    Timing, UPDATE_EVERY, V4_FIRMWARE, V4_LEN, V4_MAX_LEDS, V4_SERIAL, WRITE_RAM, allowed_memory,
    allowed_v4, find, V3_IDS, memory_request, read_ram, v4_frame, v4_read, write_ram, Format, HEADSETS,
};
use super::*;
use crate::hid_util::MockIo;

// Section 13, as the description prints them.
const G6: &str = "
00: 04 40 03 11 89 FF 80 00 00 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00
";
const G7: &str = "
00: 04 40 01 17 2D 01 00 00 00 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00
";
const G8: &str = "
00: 04 00 01 17 2D 00 00 00 00 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00 00 00 00 00
";
const G8_ANSWER: &str = "
00: 05 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32: 00
";
const G9: &str = "
00: 02 00 60 00 00 00 20 0F 03 00 00 00 00 00 08 00
16: FF 00 00 FF 00 00 FF 00 00 FF 00 00 FF 00 00 FF
32: 00 00 FF 00 00 FF 00 00 FF 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
";

const ORANGE: Rgb = Rgb::new(0xFF, 0x80, 0x00);
const GREEN: Rgb = Rgb::new(0, 0xFF, 0);

fn golden(dump: &str) -> Vec<u8> {
    dump.lines()
        .filter_map(|line| line.split_once(':'))
        .flat_map(|(_, bytes)| {
            bytes
                .split_whitespace()
                .map(|b| u8::from_str_radix(b, 16).unwrap())
        })
        .collect()
}

type Script = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;

/// A scripted headset: every output report must pass its format's allow-list or
/// the test fails there and then; the script's answers become input reports.
#[derive(Clone)]
struct Headphones {
    mock: MockIo,
    format: Format,
    script: Arc<Mutex<Script>>,
}

impl Headphones {
    fn writes(&self) -> Vec<Vec<u8>> {
        self.mock.writes()
    }

    fn clear(&self) {
        self.mock.clear();
    }
}

impl HidIo for Headphones {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let check = match self.format {
            Format::Memory(group) => allowed_memory(data, group),
            Format::V4 { receiver } => allowed_v4(data, receiver),
        };
        if let Err(why) = check {
            panic!("a report outside the allow-list reached the headset ({why}): {data:02X?}");
        }
        let answers = (*self.script.lock().unwrap())(data);
        for a in answers {
            self.mock.push_reply(a);
        }
        self.mock.write(data)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.mock.read_timeout(buf, timeout_ms)
    }

    fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
        panic!("the Kraken formats use output reports only");
    }

    fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
        panic!("the Kraken formats use input reports only");
    }
}

/// A memory-format answer: report id 05 and `data` from byte 1.
fn answer(data: &[u8]) -> Vec<u8> {
    let mut a = vec![0u8; ANSWER_LEN];
    a[0] = 0x05;
    a[1..1 + data.len()].copy_from_slice(data);
    a
}

/// A memory-format headset whose effect byte is `effect` and whose live colour is
/// `live`; it answers its reads, nothing else.
fn memory_headset(effect: u8, live: [u8; 4]) -> impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static {
    move |r: &[u8]| match (r[1], u16::from_be_bytes([r[3], r[4]])) {
        (READ_RAM, LIVE_COLOUR) => vec![answer(&live)],
        (READ_RAM, _) => vec![answer(&[effect])],
        (READ_EEPROM, 0x0030) => vec![answer(&[0x01, 0x23])],
        (READ_EEPROM, _) => vec![answer(b"PM1234567890")],
        _ => Vec::new(),
    }
}

/// A V4 headset that answers its two reads.
fn v4_headset(r: &[u8]) -> Vec<Vec<u8>> {
    if r[7] != 0x00 {
        return Vec::new();
    }
    let mut reply = r.to_vec();
    reply[1] = 0x02;
    if r[10] == V4_FIRMWARE {
        reply[13..17].copy_from_slice(&[1, 2, 3, 4]);
    } else {
        reply[13..19].copy_from_slice(b"KV4SER");
    }
    vec![reply]
}

struct Rig {
    dev: Kraken<Headphones>,
    io: Headphones,
    now: Arc<Mutex<Instant>>,
}

impl Rig {
    fn later(&self, by: Duration) {
        *self.now.lock().unwrap() += by;
    }
}

fn connect(pid: u16, script: impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static) -> Rig {
    let (dev, io, now) = connect_as(pid, pid, script);
    let dev = dev.unwrap();
    Rig { dev, io, now }
}

type Tried = (
    DeviceResult<Kraken<Headphones>>,
    Headphones,
    Arc<Mutex<Instant>>,
);

/// Opens the headset with USB id `pid` as `like`, as a device rule does.
fn connect_as(
    pid: u16,
    like: u16,
    script: impl FnMut(&[u8]) -> Vec<Vec<u8>> + Send + 'static,
) -> Tried {
    let headset = find(like).expect("a headset of section 2");
    let io = Headphones {
        mock: MockIo::new(),
        format: headset.format,
        script: Arc::new(Mutex::new(Box::new(script))),
    };
    let now = Arc::new(Mutex::new(Instant::now()));
    let meta = Meta {
        pid,
        id: format!("{DRIVER}:1532:{pid:04x}:test"),
        location: "test".into(),
        serial: None,
    };
    let dev = Kraken::connect(
        io.clone(),
        headset,
        meta,
        Clock(Some(now.clone())),
        Timing::QUICK,
    );
    (dev, io, now)
}

#[test]
fn the_v3_family_never_gets_memory_writes_even_through_a_device_rule() {
    for pid in V3_IDS {
        for like in HEADSETS {
            let (dev, io, _) = connect_as(pid, like.pid, |_: &[u8]| Vec::new());
            assert!(matches!(dev.err(), Some(DeviceError::Unsupported(_))));
            assert!(io.writes().is_empty(), "1532:{pid:04x}");
        }
    }
}

// Section 13.

#[test]
fn g6_g7_live_colour_then_effect_01() {
    let mut rig = connect(0x0510, memory_headset(0x0B, [1, 2, 3, 0xFF]));
    assert_eq!(rig.dev.info().name, "Razer Kraken 7.1 V2");
    assert_eq!(rig.dev.info().kind, DeviceKind::Headset);
    assert_eq!(rig.dev.info().serial.as_deref(), Some("PM1234567890"));
    assert_eq!(rig.dev.info().firmware.as_deref(), Some("1.23"));
    rig.dev.start().unwrap();
    rig.io.clear();
    rig.dev.write_frame(&[ORANGE]).unwrap();
    assert_eq!(rig.io.writes(), [golden(G6), golden(G7)]);
}

#[test]
fn g8_effect_read_and_its_answer() {
    assert_eq!(read_ram(Group::B.effect_at(), 1).to_vec(), golden(G8));
    let mut rig = connect(0x0510, |r: &[u8]| {
        if r[1] == READ_RAM && r[3..5] == [0x17, 0x2D] {
            vec![golden(G8_ANSWER)]
        } else {
            Vec::new()
        }
    });
    rig.dev.start().unwrap();
    assert!(rig.io.writes().contains(&golden(G8)));
    rig.dev.write_frame(&[ORANGE]).unwrap();
    rig.io.clear();
    rig.dev.stop().unwrap();
    // The live colour wasn't answered, so only the effect byte, 01, goes back.
    assert_eq!(rig.io.writes(), [golden(G7)]);
}

#[test]
fn g9_v4_frame_row_on_the_cable_and_the_receiver() {
    let mut rig = connect(0x056B, v4_headset);
    assert_eq!(rig.dev.info().name, "Razer Kraken V4 (wired)");
    assert_eq!(rig.dev.info().firmware.as_deref(), Some("1.2.3.4"));
    assert_eq!(rig.dev.info().serial.as_deref(), Some("KV4SER"));
    rig.dev.start().unwrap();
    rig.io.clear();
    rig.dev.write_frame(&[GREEN; 9]).unwrap();
    assert_eq!(rig.io.writes(), [golden(G9)]);
    let mut wireless = connect(0x056C, |_: &[u8]| Vec::new());
    assert_eq!(wireless.dev.info().name, "Razer Kraken V4 (wireless)");
    wireless.dev.start().unwrap();
    wireless.io.clear();
    wireless.dev.write_frame(&[GREEN; 9]).unwrap();
    let mut g9 = golden(G9);
    g9[9] = 0x80;
    assert_eq!(wireless.io.writes(), [g9]);
}

// Section 7.

#[test]
fn the_memory_format_puts_back_what_it_read() {
    let mut rig = connect(0x0527, memory_headset(0x29, [1, 2, 3, 0xFF]));
    rig.io.clear();
    rig.dev.start().unwrap();
    assert_eq!(
        rig.io.writes(),
        [
            read_ram(Group::B.effect_at(), 1).to_vec(),
            read_ram(LIVE_COLOUR, 4).to_vec(),
        ]
    );
    rig.dev.write_frame(&[ORANGE]).unwrap();
    rig.io.clear();
    rig.dev.stop().unwrap();
    assert_eq!(
        rig.io.writes(),
        [
            write_ram(LIVE_COLOUR, &[1, 2, 3, 0xFF]).to_vec(),
            write_ram(0x172D, &[0x29]).to_vec(),
        ]
    );
    // Group A: the effect byte at 10 08.
    let mut a = connect(0x0504, memory_headset(0x05, [0; 4]));
    a.dev.start().unwrap();
    a.io.clear();
    a.dev.write_frame(&[ORANGE]).unwrap();
    assert_eq!(a.io.writes()[1], write_ram(0x1008, &[EFFECT_STATIC]).to_vec());
}

#[test]
fn an_unknown_effect_byte_isnt_put_back() {
    let mut rig = connect(0x0510, memory_headset(0x42, [1, 2, 3, 4]));
    rig.dev.start().unwrap();
    rig.dev.write_frame(&[ORANGE]).unwrap();
    rig.io.clear();
    rig.dev.stop().unwrap();
    assert_eq!(rig.io.writes(), [write_ram(LIVE_COLOUR, &[1, 2, 3, 4]).to_vec()]);
}

#[test]
fn the_memory_format_writes_only_changes_ten_times_a_second() {
    let mut rig = connect(0x0510, memory_headset(0x01, [0; 4]));
    rig.dev.start().unwrap();
    rig.io.clear();
    rig.dev.write_frame(&[ORANGE]).unwrap();
    assert_eq!(rig.io.writes().len(), 2);
    // The same colour: nothing.
    rig.later(Duration::from_secs(1));
    rig.dev.write_frame(&[ORANGE]).unwrap();
    rig.dev.keepalive().unwrap();
    assert_eq!(rig.io.writes().len(), 2);
    // A new colour too soon waits; the keepalive sends it once the time is up.
    rig.dev.write_frame(&[GREEN]).unwrap();
    assert_eq!(rig.io.writes().len(), 4);
    rig.later(UPDATE_EVERY / 2);
    rig.dev.write_frame(&[ORANGE]).unwrap();
    rig.dev.write_frame(&[Rgb::new(1, 2, 3)]).unwrap();
    assert_eq!(rig.io.writes().len(), 4, "less than 100 ms later");
    rig.later(UPDATE_EVERY);
    rig.dev.keepalive().unwrap();
    let w = rig.io.writes();
    assert_eq!(w.len(), 6);
    assert_eq!(w[4], write_ram(LIVE_COLOUR, &[1, 2, 3]).to_vec(), "the newest colour");
    assert_eq!(
        rig.dev.capabilities().output.still(),
        Some(Duration::from_secs(1)),
        "no moving effects: it may store every colour"
    );
}

#[test]
fn the_classic_kraken_turns_its_logo_on_and_off() {
    let mut rig = connect(0x0501, memory_headset(0x01, [0; 4]));
    assert_eq!(rig.dev.zones()[0].name, "Logo");
    rig.dev.start().unwrap();
    rig.io.clear();
    rig.dev.write_frame(&[ORANGE]).unwrap();
    rig.later(Duration::from_secs(1));
    rig.dev.write_frame(&[GREEN]).unwrap();
    rig.later(Duration::from_secs(1));
    rig.dev.write_frame(&[Rgb::BLACK]).unwrap();
    assert_eq!(
        rig.io.writes(),
        [
            write_ram(0x1008, &[0x01]).to_vec(),
            write_ram(0x1008, &[0x00]).to_vec(),
        ],
        "no colour, and nothing while it stays on"
    );
    rig.io.clear();
    rig.dev.stop().unwrap();
    assert_eq!(rig.io.writes(), [write_ram(0x1008, &[0x01]).to_vec()]);
    for pid in [0x0501, 0x0506] {
        let caps = connect(pid, |_: &[u8]| Vec::new()).dev.capabilities();
        assert!(caps.notes.iter().any(|n| n.contains("no colour")));
    }
}

#[test]
fn the_v4_hands_back_nothing_and_repeats_its_frame() {
    let mut rig = connect(0x0587, |_: &[u8]| Vec::new());
    assert_eq!(rig.dev.zones().len(), 2, "headset and ears");
    rig.dev.start().unwrap();
    assert!(rig.io.writes().iter().all(|w| w[7] == 0x00), "only the two reads so far");
    rig.io.clear();
    let mut colors = vec![GREEN; 10];
    colors[9] = ORANGE;
    rig.dev.write_frame(&colors).unwrap();
    rig.dev.keepalive().unwrap();
    let w = rig.io.writes();
    assert_eq!(w.len(), 2);
    assert_eq!(w[0], w[1]);
    assert_eq!(w[0].to_vec(), v4_frame(false, &colors).to_vec());
    assert_eq!(w[0][6], 5 + 3 * 10);
    rig.io.clear();
    rig.dev.stop().unwrap();
    assert!(rig.io.writes().is_empty());
}

#[test]
fn every_headset_runs_within_its_allow_list() {
    for h in HEADSETS {
        let script = move |r: &[u8]| match h.format {
            Format::Memory(_) => memory_headset(0x01, [9, 9, 9, 9])(r),
            Format::V4 { .. } => v4_headset(r),
        };
        let mut rig = connect(h.pid, script);
        let n = rig.dev.total_leds();
        rig.dev.start().unwrap();
        rig.dev.write_frame(&vec![ORANGE; n]).unwrap();
        rig.later(Duration::from_secs(1));
        rig.dev.write_frame(&vec![GREEN; n]).unwrap();
        rig.dev.keepalive().unwrap();
        rig.dev.stop().unwrap();
        assert!(rig.dev.write_frame(&[]).is_err(), "{}: a frame of the wrong length", h.name);
    }
}

// Sections 6 and 11: the allow-lists.

#[test]
fn the_memory_format_lets_out_only_section_6_3() {
    for group in [Group::Classic, Group::A, Group::B] {
        let effect = group.effect_at();
        let colour = group != Group::Classic;
        let ok = |r: [u8; MEMORY_LEN]| allowed_memory(&r, group).is_ok();
        assert!(ok(read_ram(effect, 1)));
        assert!(ok(memory_request(READ_EEPROM, 0x0030, 2, &[])));
        assert!(ok(memory_request(READ_EEPROM, 0x7F00, 0x16, &[])));
        assert!(ok(write_ram(effect, &[0x00])) && ok(write_ram(effect, &[0x01])));
        assert_eq!(ok(read_ram(LIVE_COLOUR, 4)), colour);
        assert_eq!(ok(write_ram(LIVE_COLOUR, &[1, 2, 3])), colour);
        assert_eq!(ok(write_ram(LIVE_COLOUR, &[1, 2, 3, 4])), colour);
        assert_eq!(ok(write_ram(effect, &[0x29])), colour, "breathing, put back");
        // Section 11: any other "what to do" byte.
        for op in (0..=255u8).filter(|op| ![READ_RAM, READ_EEPROM, WRITE_RAM].contains(op)) {
            assert!(!ok(memory_request(op, effect, 1, &[0x01])), "{op:02X}");
        }
        // Writes outside the effect byte and 11 89 to 11 8C: the static and
        // breathing colours, the other group's effect byte, EEPROM addresses.
        for addr in [
            0x15DE, 0x1741, 0x1745, 0x1749, 0x174D, 0x1751, 0x1755, 0x0030, 0x7F00, 0x118A,
        ] {
            assert!(!ok(write_ram(addr, &[0x01])), "{addr:04X}");
            assert!(!ok(write_ram(addr, &[1, 2, 3])), "{addr:04X}");
        }
        let other = if effect == 0x1008 { 0x172D } else { 0x1008 };
        assert!(!ok(write_ram(other, &[0x01])));
        // Unknown effect bytes, too many bytes, bytes past the count, reads that
        // carry data, other lengths.
        assert!(!ok(write_ram(effect, &[0x02])));
        assert!(!ok(write_ram(effect, &[0x01, 0x01])));
        assert!(!ok(write_ram(LIVE_COLOUR, &[1, 2, 3, 4, 5])));
        let mut past = write_ram(LIVE_COLOUR, &[1, 2, 3]);
        past[9] = 0x01;
        assert!(!ok(past));
        assert!(!ok(memory_request(READ_RAM, effect, 1, &[0x01])));
        assert!(!ok(memory_request(READ_EEPROM, 0x0030, 4, &[])));
        let r = read_ram(effect, 1);
        assert!(allowed_memory(&r[..36], group).is_err());
        let mut id = r;
        id[0] = 0x40;
        assert!(!ok(id), "the Kraken V3 format's report id");
    }
}

#[test]
fn the_v4_format_lets_out_only_section_6_4() {
    for receiver in [false, true] {
        let ok = |r: &[u8]| allowed_v4(r, receiver).is_ok();
        assert!(ok(&v4_frame(receiver, &[GREEN; 9])));
        assert!(ok(&v4_frame(receiver, &[GREEN; V4_MAX_LEDS])));
        assert!(ok(&v4_read(receiver, V4_FIRMWARE)) && ok(&v4_read(receiver, V4_SERIAL)));
        // The other wireless flag.
        assert!(!ok(&v4_frame(!receiver, &[GREEN; 9])));
        // Section 11: the effect (C0) and brightness (C1) forms of 00 00.
        let mut effect = v4_read(receiver, V4_FIRMWARE);
        effect[10..14].copy_from_slice(&[0xC0, 0x00, 0x01, 0x01]);
        assert!(!ok(&effect));
        let mut brightness = v4_read(receiver, V4_FIRMWARE);
        brightness[10..14].copy_from_slice(&[0xC1, 0x00, 0x01, 0xFF]);
        assert!(!ok(&brightness));
        // Every other class and id.
        let frame = v4_frame(receiver, &[GREEN; 9]);
        for class in 0..=255u8 {
            for id in 0..=255u8 {
                if (class, id) == (0x0F, 0x03) || (class, id) == (0x00, 0x00) {
                    continue;
                }
                let mut r = frame;
                r[7] = class;
                r[8] = id;
                assert!(!ok(&r), "{class:02X} {id:02X}");
            }
        }
        // Header bytes: report id, status, transaction id, packet count, protocol
        // type, checksum (sent as 00), reserved; a size that doesn't match.
        for (at, value) in [
            (0, 0x00),
            (1, 0x02),
            (2, 0x1F),
            (3, 0x01),
            (5, 0x01),
            (62, 0x55),
            (63, 0x01),
        ] {
            let mut r = frame;
            r[at] = value;
            assert!(!ok(&r), "byte {at}");
        }
        let mut r = frame;
        r[6] += 3;
        assert!(!ok(&r));
        assert!(!ok(&frame[..63]));
        assert_eq!(frame.len(), V4_LEN);
    }
}

#[test]
fn the_kraken_ids_follow_section_2() {
    for (pid, format) in [
        (0x0501, Format::Memory(Group::Classic)),
        (0x0506, Format::Memory(Group::Classic)),
        (0x0504, Format::Memory(Group::A)),
        (0x0510, Format::Memory(Group::B)),
        (0x0520, Format::Memory(Group::B)),
        (0x0527, Format::Memory(Group::B)),
        (0x056B, Format::V4 { receiver: false }),
        (0x056C, Format::V4 { receiver: true }),
        (0x0587, Format::V4 { receiver: false }),
        (0x0588, Format::V4 { receiver: true }),
    ] {
        assert_eq!(find(pid).unwrap().format, format, "1532:{pid:04x}");
    }
    // Section 16.1.
    for (pid, receiver, leds, name) in [
        (0x0567, false, 9, "Razer Kraken V4 Pro (wired)"),
        (0x0568, true, 9, "Razer Kraken V4 Pro (wireless)"),
        (0x0574, true, 6, "Razer Barracuda X Chroma"),
    ] {
        assert_eq!(find(pid).unwrap().format, Format::V4 { receiver });
        let rig = connect(pid, v4_headset);
        assert_eq!(rig.dev.total_leds(), leds);
        assert_eq!(rig.dev.info().name, name);
    }
    assert_eq!(HEADSETS.len(), 13);
    // Not opened: the Kraken V3 family, 1532:0560 with it (section 16.3).
    for pid in V3_IDS {
        assert!(find(pid).is_none());
        assert!(SUPPORTED.iter().all(|e| e.pid != Some(pid)));
    }
    assert!(V3_IDS.contains(&0x0560));
    // The memory format's interface 3 and the V4 format's interface 5.
    for e in SUPPORTED.iter().filter(|e| find(e.pid.unwrap()).is_some()) {
        let h = find(e.pid.unwrap()).unwrap();
        let (interface, usage) = match h.format {
            Format::Memory(_) => (3, (0x000C, 0x0001)),
            // By analogy on Windows, the interface alone on Linux (section 16.1).
            Format::V4 { .. } if h.pid == 0x0574 => {
                assert_eq!(e.interface, Some(3));
                continue;
            }
            Format::V4 { .. } => (5, (0xFF14, 0x0001)),
        };
        assert_eq!(e.interface, Some(interface), "{}", e.name);
        assert_eq!((e.usage_page, e.usage), (Some(usage.0), Some(usage.1)), "{}", e.name);
    }
}

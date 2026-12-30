use super::*;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

fn hex(lines: &[&str]) -> Vec<u8> {
    lines
        .iter()
        .flat_map(|l| l.split_whitespace())
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

/// The example descriptor of HUTRR84 §4 (USB-IF), 327 bytes, report ids 1 to 6.
/// TinyUSB's `TUD_HID_REPORT_DESC_LIGHTING(1)` (MIT) makes the same bytes.
const HUTRR84: &[&str] = &[
    "05 59 09 01 a1 01 85 01 09 02 a1 02 09 03 15 00 27 ff ff 00 00 75 10 95",
    "01 b1 03 09 04 09 05 09 06 09 07 09 08 15 00 27 ff ff ff 7f 75 20 95 05",
    "b1 03 c0 85 02 09 20 a1 02 09 21 15 00 27 ff ff 00 00 75 10 95 01 b1 02",
    "c0 85 03 09 22 a1 02 09 21 15 00 27 ff ff 00 00 75 10 95 01 b1 02 09 23",
    "09 24 09 25 09 27 09 26 15 00 27 ff ff ff 7f 75 20 95 05 b1 02 09 28 09",
    "29 09 2a 09 2b 09 2c 09 2d 15 00 26 ff 00 75 08 95 06 b1 02 c0 85 04 09",
    "50 a1 02 09 03 09 55 15 00 25 08 75 08 95 02 b1 02 09 21 15 00 27 ff ff",
    "00 00 75 10 95 08 b1 02 09 51 09 52 09 53 09 54 09 51 09 52 09 53 09 54",
    "09 51 09 52 09 53 09 54 09 51 09 52 09 53 09 54 09 51 09 52 09 53 09 54",
    "09 51 09 52 09 53 09 54 09 51 09 52 09 53 09 54 09 51 09 52 09 53 09 54",
    "15 00 26 ff 00 75 08 95 20 b1 02 c0 85 05 09 60 a1 02 09 55 15 00 25 08",
    "75 08 95 01 b1 02 09 61 09 62 15 00 27 ff ff 00 00 75 10 95 02 b1 02 09",
    "51 09 52 09 53 09 54 15 00 26 ff 00 75 08 95 04 b1 02 c0 85 06 09 70 a1",
    "02 09 71 15 00 25 01 75 08 95 01 b1 02 c0 c0",
];

/// The descriptor of Microsoft's Arduino LampArray library
/// (github.com/microsoft/ArduinoHidForWindows, `src/LampArrayReportDescriptor.h`,
/// MIT), 292 bytes: the same reports, written with fewer items (globals carried
/// over between reports) and LampUpdateFlags at most 1.
const ARDUINO: &[&str] = &[
    "05 59 09 01 a1 01 85 01 09 02 a1 02 09 03 15 00 27 ff ff 00 00 95 01 75",
    "10 b1 03 09 04 09 05 09 06 09 07 09 08 27 ff ff ff 7f 95 05 75 20 b1 03",
    "c0 85 02 09 20 a1 02 09 21 27 ff ff 00 00 95 01 75 10 b1 02 c0 85 03 09",
    "22 a1 02 09 21 b1 02 09 23 09 24 09 25 09 27 09 26 27 ff ff ff 7f 95 05",
    "75 20 b1 02 09 28 09 29 09 2a 09 2b 09 2c 09 2d 26 ff 00 95 06 75 08 b1",
    "02 c0 85 04 09 50 a1 02 09 03 25 08 95 01 b1 02 09 55 25 01 b1 02 09 21",
    "27 ff ff 00 00 95 08 75 10 b1 02 09 51 09 52 09 53 09 54 09 51 09 52 09",
    "53 09 54 09 51 09 52 09 53 09 54 09 51 09 52 09 53 09 54 09 51 09 52 09",
    "53 09 54 09 51 09 52 09 53 09 54 09 51 09 52 09 53 09 54 09 51 09 52 09",
    "53 09 54 26 ff 00 95 20 75 08 b1 02 c0 85 05 09 60 a1 02 09 55 25 01 95",
    "01 b1 02 09 61 09 62 27 ff ff 00 00 95 02 75 10 b1 02 09 51 09 52 09 53",
    "09 54 26 ff 00 95 04 75 08 b1 02 c0 85 06 09 70 a1 02 09 71 25 01 95 01",
    "b1 02 c0 c0",
];

/// A layout no sample has: ids 0x10 on, a padding byte, usage ranges, 8-bit lamp
/// ids, a 16-bit InputBinding, four lamps per update, updates as output reports,
/// and no range or control report.
const ODD: &[&str] = &[
    "05 59 09 01 a1 01",
    "85 10 09 02 a1 02 09 03 15 00 26 ff 00 75 08 95 01 b1 03 75 08 95 01 b1 01",
    "19 04 29 08 15 00 27 ff ff ff 7f 75 20 95 05 b1 03 c0",
    "85 11 09 20 a1 02 09 21 15 00 26 ff 00 75 08 95 01 b1 02 c0",
    "85 12 09 22 a1 02 09 21 15 00 26 ff 00 75 08 95 01 b1 02",
    "19 23 29 25 15 00 27 ff ff ff 7f 75 20 95 03 b1 02 09 27 09 26 95 02 b1 02",
    "19 28 29 2c 15 00 26 ff 00 75 08 95 05 b1 02",
    "09 2d 15 00 27 ff ff 00 00 75 10 95 01 b1 02 c0",
    "85 13 09 50 a1 02 09 03 15 00 25 04 75 08 95 01 91 02 09 55 25 01 91 02",
    "09 21 26 ff 00 95 04 91 02",
    "09 51 09 52 09 53 09 54 09 51 09 52 09 53 09 54",
    "09 51 09 52 09 53 09 54 09 51 09 52 09 53 09 54 95 10 91 02 c0",
    "c0",
];

/// The HUTRR84 descriptor with report ids `first` to `first + 5`, and its updates
/// as output reports if `output`, walking it item by item.
fn lighting(first: u8, output: bool) -> Vec<u8> {
    let mut d = hex(HUTRR84);
    let mut at = 0;
    let mut nth = 0;
    let mut report = 0;
    while at < d.len() {
        let size = [0, 1, 2, 4][usize::from(d[at] & 3)];
        if d[at] == 0x85 {
            d[at + 1] = first + nth;
            report = nth;
            nth += 1;
        } else if d[at] == 0xB1 && output && (report == 3 || report == 4) {
            d[at] = 0x91;
        }
        at += 1 + size;
    }
    d
}

/// One lamp of the fake device.
#[derive(Clone, Debug)]
struct FakeLamp {
    /// X, Y, Z in micrometres.
    pos: [u32; 3],
    levels: [u8; 4],
    programmable: bool,
    binding: u8,
    purposes: u32,
}

/// A LampArray as HUTRR84 describes it, in the example's layout (report ids from
/// `first`): it answers attribute reads, counts the lamp id up after each
/// response, drops updates the spec says to drop, and stalls on anything else.
struct State {
    first: u8,
    kind: u32,
    interval_us: u32,
    size_um: [u32; 3],
    lamps: Vec<FakeLamp>,
    /// The lamp the next response describes.
    next: u16,
    ignore_requests: bool,
    /// Never counts the lamp id up by itself.
    stuck: bool,
    output: bool,
    autonomous: bool,
    /// The lamps as shown: red, green, blue, intensity.
    shown: Vec<[u8; 4]>,
    /// Updates dropped (while autonomous, or invalid).
    dropped: usize,
    /// Every report from the host: (feature, bytes).
    log: Vec<(bool, Vec<u8>)>,
    fail: bool,
}

#[derive(Clone)]
struct Fake(Arc<Mutex<State>>);

const STALL: &str = "Broken pipe (os error 32)";

impl Fake {
    fn new(first: u8, lamps: Vec<FakeLamp>) -> Self {
        let n = lamps.len();
        Fake(Arc::new(Mutex::new(State {
            first,
            kind: KIND_KEYBOARD,
            interval_us: 2_000,
            size_um: [120_000, 100_000, 30_000],
            lamps,
            next: 0,
            ignore_requests: false,
            stuck: false,
            output: false,
            autonomous: true,
            shown: vec![[0; 4]; n],
            dropped: 0,
            log: Vec::new(),
            fail: false,
        })))
    }

    fn s(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    /// The reports sent since the last call.
    fn take(&self) -> Vec<(bool, Vec<u8>)> {
        std::mem::take(&mut self.s().log)
    }
}

impl State {
    fn fits(&self, id: usize, v: [u8; 4]) -> bool {
        id < self.lamps.len() && (0..4).all(|c| v[c] <= self.lamps[id].levels[c])
    }

    fn update(&mut self, data: &[u8]) {
        if self.autonomous {
            self.dropped += 1;
            return;
        }
        let u16_at = |i: usize| usize::from(u16::from_le_bytes([data[i], data[i + 1]]));
        let rgbi = |i: usize| -> [u8; 4] { data[i..i + 4].try_into().unwrap() };
        match data[0] - self.first {
            3 => {
                let count = usize::from(data[1]);
                let ids: Vec<usize> = (0..count.min(8)).map(|k| u16_at(3 + 2 * k)).collect();
                let values: Vec<[u8; 4]> = (0..count.min(8)).map(|k| rgbi(19 + 4 * k)).collect();
                let unique = ids.iter().collect::<HashSet<_>>().len() == ids.len();
                let ok = count <= 8
                    && unique
                    && ids.iter().zip(&values).all(|(&id, &v)| self.fits(id, v));
                if !ok {
                    self.dropped += 1;
                    return;
                }
                for (id, v) in ids.into_iter().zip(values) {
                    self.shown[id] = v;
                }
            }
            4 => {
                let (start, end, v) = (u16_at(2), u16_at(4), rgbi(6));
                if start > end
                    || end >= self.lamps.len()
                    || !(start..=end).all(|id| self.fits(id, v))
                {
                    self.dropped += 1;
                    return;
                }
                self.shown[start..=end].fill(v);
            }
            _ => unreachable!(),
        }
    }
}

impl HidIo for Fake {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let mut s = self.s();
        s.log.push((false, data.to_vec()));
        let kind = data[0].wrapping_sub(s.first);
        if s.fail || !s.output || !(kind == 3 || kind == 4) {
            return Err(DeviceError::Io(STALL.into()));
        }
        s.update(data);
        Ok(data.len())
    }

    fn read_timeout(&mut self, _buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
        Err(DeviceError::Timeout)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        let mut s = self.s();
        s.log.push((true, data.to_vec()));
        if s.fail {
            return Err(DeviceError::Io(STALL.into()));
        }
        match data[0].wrapping_sub(s.first) {
            1 if data.len() == 3 => {
                if !s.ignore_requests {
                    s.next = u16::from_le_bytes([data[1], data[2]]);
                }
            }
            3 | 4 if !s.output => s.update(data),
            5 if data.len() == 2 => s.autonomous = data[1] != 0,
            _ => return Err(DeviceError::Io(STALL.into())),
        }
        Ok(())
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        let mut s = self.s();
        let mut reply = vec![buf[0]];
        match buf[0].wrapping_sub(s.first) {
            0 => {
                reply.extend((s.lamps.len() as u16).to_le_bytes());
                for v in [
                    s.size_um[0],
                    s.size_um[1],
                    s.size_um[2],
                    s.kind,
                    s.interval_us,
                ] {
                    reply.extend(v.to_le_bytes());
                }
            }
            2 => {
                let id = usize::from(s.next) % s.lamps.len();
                let l = s.lamps[id].clone();
                reply.extend((id as u16).to_le_bytes());
                // X, Y, Z, UpdateLatency, LampPurposes: the example's order.
                for v in [l.pos[0], l.pos[1], l.pos[2], 1_000, l.purposes] {
                    reply.extend(v.to_le_bytes());
                }
                reply.extend(l.levels);
                reply.extend([u8::from(l.programmable), l.binding]);
                if !s.stuck {
                    s.next = ((id + 1) % s.lamps.len()) as u16;
                }
            }
            _ => return Err(DeviceError::Io(STALL.into())),
        }
        buf[..reply.len()].copy_from_slice(&reply);
        Ok(reply.len())
    }
}

/// Keys on a 19.05 mm grid with their usages, then a logo of a fixed colour and
/// an on/off status light: 20 lamps.
fn keyboard_lamps() -> Vec<FakeLamp> {
    let keys = [
        0x29, 0x3A, 0x3B, 0x3C, 0x3D, 0x35, 0x1E, 0x1F, 0x20, 0x21, 0x2B, 0x14, 0x1A, 0x08, 0x15,
        0xE1, 0x1D, 0x2C,
    ];
    let mut lamps: Vec<FakeLamp> = keys
        .iter()
        .enumerate()
        .map(|(i, &key)| FakeLamp {
            pos: [
                10_000 + (i % 6) as u32 * 19_050,
                10_000 + (i / 6) as u32 * 19_050,
                5_000,
            ],
            levels: [255, 255, 255, 1],
            programmable: true,
            binding: key,
            purposes: 0x01,
        })
        .collect();
    lamps.push(FakeLamp {
        pos: [110_000, 90_000, 5_000],
        levels: [255, 255, 255, 10],
        programmable: false,
        binding: 0,
        purposes: PURPOSE_BRANDING,
    });
    lamps.push(FakeLamp {
        pos: [110_000, 10_000, 5_000],
        levels: [1, 1, 1, 1],
        programmable: true,
        binding: 0,
        purposes: PURPOSE_STATUS,
    });
    lamps
}

fn meta() -> Meta {
    Meta {
        id: "hid_lamparray:test".into(),
        vendor: "Contoso".into(),
        name: "Contoso Keyboard".into(),
        location: "/dev/hidraw-test".into(),
        serial: None,
    }
}

fn open_fake(desc: &[u8], fake: &Fake) -> LampArray<Fake> {
    LampArray::new(fake.clone(), desc, meta()).unwrap()
}

fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

#[test]
fn the_examples_reports_are_found_where_hutrr84_puts_them() {
    for desc in [hex(HUTRR84), hex(ARDUINO)] {
        let r = reports(&desc).unwrap();
        let ids_lens = [&r.attributes, &r.request, &r.response, &r.multi]
            .iter()
            .map(|r| (r.id, r.len, r.kind))
            .collect::<Vec<_>>();
        assert_eq!(
            ids_lens,
            [
                (1, 22, Kind::Feature),
                (2, 2, Kind::Feature),
                (3, 28, Kind::Feature),
                (4, 50, Kind::Feature)
            ]
        );
        let (range, control) = (r.range.as_ref().unwrap(), r.control.as_ref().unwrap());
        assert_eq!((range.id, range.len, control.id, control.len), (5, 9, 6, 1));
        assert_eq!((r.slots, r.feature_len, r.more), (8, 50, 0));
        // UpdateLatency (0x27) comes before LampPurposes (0x26) in the example.
        let at = |u| r.response.nth(u, 0).unwrap().offset;
        assert_eq!(
            (at(LAMP_ID), at(POSITION_X), at(0x27), at(LAMP_PURPOSES)),
            (0, 16, 112, 144)
        );
        assert_eq!((at(RED_LEVEL_COUNT), at(INPUT_BINDING)), (176, 216));
        // Slot 7: its lamp id, and its red value after all the ids.
        let multi = |u, n| r.multi.nth(u, n).unwrap().offset;
        assert_eq!(
            (
                multi(LAMP_ID, 7),
                multi(RED_UPDATE, 0),
                multi(INTENSITY_UPDATE, 7)
            ),
            (128, 144, 392)
        );
    }
    // The Arduino library allows LampUpdateFlags 0 to 1 only.
    let arduino = reports(&hex(ARDUINO)).unwrap();
    assert_eq!(arduino.multi.nth(LAMP_UPDATE_FLAGS, 0).unwrap().max, 1);
}

#[test]
fn reports_are_found_under_other_ids_and_layouts() {
    // Microsoft's RP2040 sample: a keyboard on report 1, the lighting on 2 to 7.
    let mut sample = descriptor::KEYBOARD.to_vec();
    sample.extend(lighting(2, false));
    let r = reports(&sample).unwrap();
    assert_eq!(
        (
            r.attributes.id,
            r.request.id,
            r.multi.id,
            r.control.unwrap().id
        ),
        (2, 3, 5, 7)
    );
    // Acer's laptops: 0x81 to 0x86.
    let r = reports(&lighting(0x81, false)).unwrap();
    assert_eq!((r.attributes.id, r.range.unwrap().id), (0x81, 0x85));
    // Updates as output reports.
    let r = reports(&lighting(1, true)).unwrap();
    assert_eq!(
        (r.multi.kind, r.range.unwrap().kind),
        (Kind::Output, Kind::Output)
    );
    assert_eq!(r.attributes.kind, Kind::Feature);

    let odd = reports(&hex(ODD)).unwrap();
    assert_eq!((odd.attributes.id, odd.attributes.len), (0x10, 22));
    let attr = |u| odd.attributes.nth(u, 0).unwrap().offset;
    assert_eq!(
        (
            attr(LAMP_COUNT),
            attr(BOUNDING_BOX_WIDTH),
            attr(MIN_UPDATE_INTERVAL)
        ),
        (0, 16, 144)
    );
    let resp = |u| *odd.response.nth(u, 0).unwrap();
    assert_eq!(
        (
            resp(POSITION_Y).offset,
            resp(LAMP_PURPOSES).offset,
            resp(IS_PROGRAMMABLE).offset
        ),
        (40, 136, 200)
    );
    assert_eq!(
        (resp(INPUT_BINDING).offset, resp(INPUT_BINDING).size),
        (208, 16)
    );
    assert_eq!(
        (odd.request.len, odd.multi.kind, odd.multi.len, odd.slots),
        (1, Kind::Output, 22, 4)
    );
    assert!(odd.range.is_none() && odd.control.is_none());
}

#[test]
fn a_descriptor_without_a_whole_lamparray_is_refused() {
    let no = reports(descriptor::KEYBOARD).unwrap_err();
    assert!(no.contains("no LampArray"), "{no}");
    // A response without level counts: lamps whose colours can't be scaled.
    let mut d = hex(HUTRR84);
    for w in 0..d.len() - 1 {
        if d[w] == 0x09 && (0x28..=0x2B).contains(&d[w + 1]) {
            d[w + 1] = 0x2C;
        }
    }
    let err = reports(&d).unwrap_err();
    assert!(err.contains("LampAttributesResponse"), "{err}");
    assert!(
        reports(&[0x05, 0x59, 0x09, 0x01, 0xA1, 0x01]).is_err(),
        "never closed"
    );
}

/// A descriptor is the device's own word: one whose few bytes claim tens of
/// thousands of values in a report (and that for a report id after another) is
/// refused instead of having them all listed in memory.
#[test]
fn a_descriptor_that_claims_a_flood_of_values_is_refused() {
    let mut d = vec![0x05, 0x59, 0x09, 0x01, 0xA1, 0x01];
    for id in 1..=200u8 {
        // Report `id`: 65535 one-bit lamp counts, a feature.
        d.extend_from_slice(&[0x85, id, 0x09, 0x03, 0x75, 0x01, 0x96, 0xFF, 0xFF, 0xB1, 0x02]);
    }
    d.push(0xC0);
    let err = reports(&d).unwrap_err();
    assert!(err.contains("more than 1024 values"), "{err}");
}

#[test]
fn opening_reads_every_lamp_into_a_drawing_with_key_names() {
    let fake = Fake::new(1, keyboard_lamps());
    let dev = open_fake(&hex(HUTRR84), &fake);
    assert_eq!(dev.info.kind, DeviceKind::Keyboard);
    assert_eq!(
        (dev.info.name.as_str(), dev.info.vendor.as_str()),
        ("Contoso Keyboard", "Contoso")
    );
    assert_eq!(dev.lamps.len(), 20);
    assert_eq!(dev.attributes.min_interval, Duration::from_millis(2));
    // Every lamp asked for, then read: 20 requests and nothing else.
    let sent = fake.take();
    assert_eq!(sent.len(), 20);
    assert!(
        sent.iter()
            .enumerate()
            .all(|(i, (feature, r))| *feature && r == &[2, i as u8, 0])
    );
    let zones = dev.zones();
    assert_eq!((zones.len(), zones[0].led_count), (1, 20));
    let names = &zones[0].led_names;
    assert_eq!(&names[..6], ["Esc", "F1", "F2", "F3", "F4", "`"]);
    assert_eq!(
        &names[15..],
        ["Left Shift", "Z", "Space", "Logo 1", "Status light 1"]
    );
    let drawing = dev.drawing().unwrap();
    assert_eq!(drawing.leds.len(), 20);
    // Seen from above: the first key 10 mm in, the next one a key further right.
    let (a, b) = (&drawing.leds[0], &drawing.leds[1]);
    assert!(
        (a.x - 10.0).abs() < 0.01 && (a.y - 10.0).abs() < 0.01,
        "{a:?}"
    );
    assert!((b.x - a.x - 19.05).abs() < 0.01, "{b:?}");
    assert_eq!(drawing.size_mm, [120.0, 100.0]);
    // The logo has a colour of its own, the status light two levels: both noted.
    let notes = dev.capabilities().notes.join(" ");
    assert!(
        notes.contains("1 of its 20 lamps have a colour of their own"),
        "{notes}"
    );
    assert!(notes.contains("only a few levels"), "{notes}");
}

#[test]
fn a_device_that_ignores_requests_still_reads_in_order() {
    let fake = Fake::new(1, keyboard_lamps());
    fake.s().ignore_requests = true;
    let dev = open_fake(&hex(HUTRR84), &fake);
    assert_eq!(
        dev.lamps.iter().map(|l| l.id).collect::<Vec<_>>(),
        (0..20).collect::<Vec<u16>>()
    );
    // One that stops counting at the last lamp but takes requests: every lamp asked.
    let sticks = Fake::new(1, keyboard_lamps());
    sticks.s().stuck = true;
    assert_eq!(open_fake(&hex(HUTRR84), &sticks).lamps.len(), 20);
    // One that describes lamp 0 whatever it is asked: refused, naming the lamp.
    let deaf = Fake::new(1, keyboard_lamps());
    deaf.s().ignore_requests = true;
    deaf.s().stuck = true;
    let err = LampArray::new(deaf, &hex(HUTRR84), meta()).err().unwrap();
    assert!(err.contains("never described lamp 1"), "{err}");
}

#[test]
fn start_takes_the_lamps_and_stop_hands_them_back() {
    let fake = Fake::new(1, keyboard_lamps());
    let mut dev = open_fake(&hex(HUTRR84), &fake);
    fake.take();
    dev.start().unwrap();
    assert_eq!(fake.take(), [(true, vec![6, 0])]);
    assert!(!fake.s().autonomous);
    dev.stop().unwrap();
    assert_eq!(fake.take(), [(true, vec![6, 1])]);
    assert!(fake.s().autonomous);
    // Stopped already: nothing more.
    dev.stop().unwrap();
    assert!(fake.take().is_empty());
}

#[test]
fn frames_go_out_in_multi_updates_completed_by_the_last() {
    let fake = Fake::new(1, keyboard_lamps());
    let mut dev = open_fake(&hex(HUTRR84), &fake);
    dev.start().unwrap();
    fake.take();
    let mut frame: Vec<Rgb> = (0..20)
        .map(|i| rgb(i as u8 * 10, 255 - i as u8, 7))
        .collect();
    dev.write_frame(&frame).unwrap();
    let sent = fake.take();
    assert_eq!(sent.len(), 3, "20 lamps, 8 a report");
    let counts: Vec<(u8, u8)> = sent.iter().map(|(_, r)| (r[1], r[2])).collect();
    assert_eq!(
        counts,
        [(8, 0), (8, 0), (4, 1)],
        "LampUpdateComplete on the last"
    );
    assert!(
        sent.iter()
            .all(|(feature, r)| *feature && r[0] == 4 && r.len() == 51)
    );
    let s = fake.s();
    assert_eq!(s.dropped, 0);
    assert_eq!(s.shown[3], [30, 252, 7, 1], "colour at full intensity");
    // The logo: its brightness only, from the brightest channel: 237 is 9 of its
    // 10 levels.
    assert_eq!(s.shown[18], [0, 0, 0, 9]);
    // On and off: 240 rounds to on, 7 to off.
    assert_eq!(s.shown[19], [1, 1, 0, 1]);
    drop(s);
    // Only what changed goes out again.
    frame[5] = rgb(1, 2, 3);
    dev.write_frame(&frame).unwrap();
    let sent = fake.take();
    assert_eq!(sent.len(), 1);
    let r = &sent[0].1;
    assert_eq!(
        (r[1], r[2], r[3], r[4]),
        (1, 1, 5, 0),
        "one lamp, complete, id 5"
    );
    assert_eq!(&r[19..23], [1, 2, 3, 1]);
    dev.write_frame(&frame).unwrap();
    assert!(fake.take().is_empty(), "nothing changed");
}

#[test]
fn one_colour_everywhere_is_one_range_update() {
    let fake = Fake::new(1, keyboard_lamps());
    // Every lamp takes the same values: drop the logo and the status light.
    fake.s().lamps.truncate(18);
    fake.s().shown.truncate(18);
    let mut dev = open_fake(&hex(HUTRR84), &fake);
    dev.start().unwrap();
    fake.take();
    dev.write_frame(&[rgb(0, 128, 255); 18]).unwrap();
    assert_eq!(
        fake.take(),
        [(true, vec![5, 1, 0, 0, 17, 0, 0, 128, 255, 1])]
    );
    assert!(fake.s().shown.iter().all(|v| *v == [0, 128, 255, 1]));
    // A change of one lamp after it is a multi update.
    let mut frame = vec![rgb(0, 128, 255); 18];
    frame[0] = rgb(9, 9, 9);
    dev.write_frame(&frame).unwrap();
    assert_eq!(fake.take()[0].1[0], 4);
}

#[test]
fn updates_go_as_output_reports_where_the_descriptor_says_so() {
    let fake = Fake::new(0x81, keyboard_lamps());
    fake.s().output = true;
    let mut dev = open_fake(&lighting(0x81, true), &fake);
    dev.start().unwrap();
    fake.take();
    dev.write_frame(&[rgb(200, 0, 0); 20]).unwrap();
    let sent = fake.take();
    assert!(
        sent.iter().all(|(feature, r)| !feature && r[0] == 0x84),
        "{sent:?}"
    );
    assert_eq!(fake.s().dropped, 0);
    assert_eq!(fake.s().shown[0], [200, 0, 0, 1]);
}

#[test]
fn frames_keep_the_minimum_update_interval() {
    let fake = Fake::new(1, keyboard_lamps());
    fake.s().interval_us = 30_000;
    let mut dev = open_fake(&hex(HUTRR84), &fake);
    dev.start().unwrap();
    dev.write_frame(&[rgb(1, 1, 1); 20]).unwrap();
    let t = Instant::now();
    dev.write_frame(&[rgb(2, 2, 2); 20]).unwrap();
    assert!(
        t.elapsed() >= Duration::from_millis(25),
        "{:?}",
        t.elapsed()
    );
    // 30 ms apart: at most 33 frames a second.
    let fps = match dev.capabilities().output {
        candela_core::device::OutputMode::Live { max_fps } => max_fps,
        _ => unreachable!(),
    };
    assert!((fps - 33.3).abs() < 0.1, "{fps}");
}

#[test]
fn the_lamps_are_taken_again_now_and_then() {
    let fake = Fake::new(1, keyboard_lamps());
    let mut dev = open_fake(&hex(HUTRR84), &fake);
    dev.start().unwrap();
    let frame = vec![rgb(10, 20, 30); 20];
    dev.write_frame(&frame).unwrap();
    // The device was reset: it runs its own lighting again.
    fake.s().autonomous = true;
    fake.take();
    // A keepalive: AutonomousMode off, then every lamp again.
    dev.keepalive().unwrap();
    let sent = fake.take();
    assert_eq!(sent[0], (true, vec![6, 0]));
    assert_eq!(sent.len(), 1 + 3);
    assert_eq!(fake.s().shown[0], [10, 20, 30, 1]);
    // An unchanged frame after REFRESH does the same.
    fake.s().autonomous = true;
    dev.refreshed = Instant::now().checked_sub(REFRESH).unwrap();
    dev.write_frame(&frame).unwrap();
    assert_eq!(fake.take().len(), 4);
    assert!(!fake.s().autonomous);
}

#[test]
fn a_still_frame_sent_again_reaches_every_lamp() {
    let fake = Fake::new(1, keyboard_lamps());
    let mut dev = open_fake(&hex(HUTRR84), &fake);
    dev.start().unwrap();
    let frame = vec![rgb(10, 20, 30); 20];
    dev.write_frame(&frame).unwrap();
    fake.take();
    // Unchanged: nothing goes out.
    dev.write_frame(&frame).unwrap();
    assert!(fake.take().is_empty());
    // The device lost it (say, another program wrote it); the service sends the
    // still frame again after forgetting what the lamps show.
    fake.s().shown[0] = [0, 0, 0, 1];
    dev.forget_shown();
    dev.write_frame(&frame).unwrap();
    assert!(!fake.take().is_empty());
    assert_eq!(fake.s().shown[0], [10, 20, 30, 1]);
    // Once: the keepalive repeats it, not the service.
    assert_eq!(dev.resend().every, None);
    assert!(dev.resend().first.is_some());
}

#[test]
fn failures_come_back_as_errors() {
    let fake = Fake::new(1, keyboard_lamps());
    let mut dev = open_fake(&hex(HUTRR84), &fake);
    dev.start().unwrap();
    fake.s().fail = true;
    assert!(dev.write_frame(&[rgb(1, 2, 3); 20]).is_err());
    assert!(dev.write_frame(&[rgb(1, 2, 3)]).is_err(), "wrong length");
    fake.s().fail = false;
    fake.take();
    // Nothing was marked sent: the whole frame goes out once the device answers.
    dev.write_frame(&[rgb(1, 2, 3); 20]).unwrap();
    assert_eq!(fake.take().iter().filter(|(_, r)| r[0] == 4).count(), 3);
    // A device that stalls on its attributes can't be opened.
    let stalls = Fake::new(1, keyboard_lamps());
    stalls.s().fail = true;
    stalls.s().first = 9; // its attributes are asked under the wrong id
    let err = LampArray::new(stalls, &hex(HUTRR84), meta()).err().unwrap();
    assert!(err.contains("reading its LampArray"), "{err}");
}

#[test]
fn levels_scale_to_each_lamp() {
    let lamp = |levels: [u32; 4], programmable: bool| Lamp {
        id: 0,
        position: [0; 3],
        purposes: 0,
        levels,
        programmable,
        binding: 0,
    };
    let c = rgb(255, 128, 0);
    assert_eq!(target(&lamp([255, 255, 255, 1], true), c), [255, 128, 0, 1]);
    assert_eq!(target(&lamp([15, 15, 15, 0], true), c), [15, 8, 0, 0]);
    assert_eq!(
        target(&lamp([1, 1, 1, 1], true), rgb(127, 128, 0)),
        [0, 1, 0, 1]
    );
    // A fixed colour, and a white lamp: brightness only.
    assert_eq!(target(&lamp([255, 0, 0, 100], false), c), [0, 0, 0, 100]);
    assert_eq!(
        target(&lamp([0, 0, 0, 255], true), rgb(0, 51, 0)),
        [0, 0, 0, 51]
    );
    assert_eq!(
        target(&lamp([0, 0, 0, 255], true), rgb(0, 0, 0)),
        [0, 0, 0, 0]
    );
}

#[test]
fn upright_devices_are_drawn_from_the_front_and_unplaced_ones_in_a_row() {
    let attributes = Attributes {
        lamps: 3,
        size: [300_000, 10_000, 200_000],
        kind: 0x07,
        min_interval: Duration::ZERO,
    };
    let lamp = |id: u16, position: [i64; 3]| Lamp {
        id,
        position,
        purposes: 0,
        levels: [255, 255, 255, 1],
        programmable: true,
        binding: 0,
    };
    // A bar standing up: its lamps spread in height (Z), not in depth (Y).
    let lamps = [
        lamp(0, [0, 5_000, 0]),
        lamp(1, [0, 5_000, 100_000]),
        lamp(2, [150_000, 5_000, 190_000]),
    ];
    let (zones, drawing) = model("Bar", &attributes, &lamps);
    assert_eq!(drawing.size_mm, [300.0, 200.0]);
    assert!((drawing.leds[1].y - 100.0).abs() < 0.01);
    assert_eq!(zones[0].led_names, ["Lamp 1", "Lamp 2", "Lamp 3"]);
    // No positions at all: a row.
    let lamps = [lamp(0, [0; 3]), lamp(1, [0; 3]), lamp(2, [0; 3])];
    let (_, drawing) = model("Bar", &attributes, &lamps);
    let xs: Vec<f32> = drawing.leds.iter().map(|l| l.x).collect();
    assert!(xs[0] < xs[1] && xs[1] < xs[2], "{xs:?}");
    assert_eq!(device_kind(0x07), DeviceKind::Other);
    assert_eq!(device_kind(KIND_MOUSE), DeviceKind::Mouse);
}

#[test]
fn keys_and_buttons_have_names() {
    assert_eq!(key_name(0x04).as_deref(), Some("A"));
    assert_eq!(key_name(0x1D).as_deref(), Some("Z"));
    assert_eq!(key_name(0x1E).as_deref(), Some("1"));
    assert_eq!(key_name(0x26).as_deref(), Some("9"));
    assert_eq!(key_name(0x27).as_deref(), Some("0"));
    assert_eq!(key_name(0x45).as_deref(), Some("F12"));
    assert_eq!(key_name(0x68).as_deref(), Some("F13"));
    assert_eq!(key_name(0x59).as_deref(), Some("KP 1"));
    assert_eq!(key_name(0xE7).as_deref(), Some("Right Win"));
    assert_eq!(key_name(0x03), None);
    let lamp = |binding, purposes| Lamp {
        id: 0,
        position: [0; 3],
        purposes,
        levels: [1; 4],
        programmable: true,
        binding,
    };
    let mouse = [
        lamp(1, 0),
        lamp(3, 0),
        lamp(0, PURPOSE_BRANDING),
        lamp(0, 0),
        lamp(0, PURPOSE_ACCENT),
    ];
    assert_eq!(
        lamp_names(KIND_MOUSE, &mouse),
        [
            "Left button",
            "Middle button",
            "Logo 1",
            "Lamp 1",
            "Accent 1"
        ]
    );
    // Two lamps under the space bar.
    let space = [lamp(0x2C, 0), lamp(0x2C, 0)];
    assert_eq!(lamp_names(KIND_KEYBOARD, &space), ["Space", "Space 2"]);
}

#[test]
fn a_lamparray_on_any_makers_device_matches_the_entry() {
    let entry = &SUPPORTED[0];
    let lighting = crate::Interface::new(0x1234, 0x5678, 1, 0x59, 0x01, "/dev/hidraw7");
    assert!(entry.matches_interface(&lighting) && entry.any_vendor());
    let keyboard = crate::Interface {
        usage_page: 0x01,
        usage: 0x06,
        ..lighting
    };
    assert!(!entry.matches_interface(&keyboard));
    let nested = crate::Interface {
        usage: 0x02,
        ..lighting
    };
    assert!(
        !entry.matches_interface(&nested),
        "a report collection isn't the array"
    );
}

/// hid-lamparray.md, 8.6, recommendation 3: the lamps are taken back every few seconds,
/// which flickers against Dynamic Lighting; the Windows note says so and how to end it.
#[test]
fn the_windows_note_tells_of_the_flicker_and_its_end() {
    assert!(WINDOWS_NOTE.contains("can flicker while Dynamic Lighting"));
    assert!(WINDOWS_NOTE.contains("off for this device ends it"));
}

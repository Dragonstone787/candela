//! The Corsair screens over the drivers' `MockIo`: the golden packets of section 13,
//! the allow-list against section 11, the limits of section 8, reply matching, the
//! XC7's LEDs and liquid temperature, and what the screen driver sends when.

use super::gate::{Gate, Report};
use super::models::{MODELS, NEVER, NEXUS, Variant};
use super::reports::{
    ANSWER_LEN, FIRMWARE, HAND_BACK, HEADER, LED_COUNT, LEDS, LIQUID, OUTPUT, OUTPUT_LEN, PIECE,
    PIECE_DATA,
};
use super::*;
use crate::encode::{encode_jpeg, jpeg_info};
use crate::transport::mock::MockBus;
use candela_core::{Device, DeviceInfo, DeviceKind, Rgb, SensorKind, ZoneLayout};
use candela_drivers::hid_util::{HidIo, MockIo};
use serde_json::json;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

const RED: Rgb = Rgb::new(255, 0, 0);

/// Tells the rigs' connections apart: they are kept by key for the whole process.
static KEYS: AtomicUsize = AtomicUsize::new(0);

/// The screen's side: the drivers' `MockIo`, plus which get-feature reports were
/// asked for (the mock answers them in turn without noting the report id).
#[derive(Clone, Default)]
struct Screen {
    io: MockIo,
    asked: Arc<Mutex<Vec<u8>>>,
}

impl HidIo for Screen {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.io.write(data)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.io.read_timeout(buf, timeout_ms)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.io.send_feature_report(data)
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.asked.lock().unwrap().push(buf[0]);
        self.io.get_feature_report(buf)
    }
}

/// One screen on a mock connection, with a virtual clock.
struct Rig {
    screen: Screen,
    bus: MockBus,
    key: String,
    /// How often the connection was opened.
    opens: Arc<AtomicUsize>,
}

impl Rig {
    fn new() -> Rig {
        Rig {
            screen: Screen::default(),
            bus: MockBus::new(),
            key: format!("test:{}", KEYS.fetch_add(1, Ordering::SeqCst)),
            opens: Arc::default(),
        }
    }

    /// The connection to the screen, opened with `lengths` if nobody holds it.
    fn link(&self, pid: u16, lengths: Lengths) -> Link {
        self.connector(pid, lengths)().unwrap()
    }

    fn connector(&self, pid: u16, lengths: Lengths) -> Box<dyn Fn() -> DeviceResult<Link> + Send> {
        let (key, clock) = (self.key.clone(), self.bus.clock());
        let (screen, opens) = (self.screen.clone(), Arc::clone(&self.opens));
        Box::new(move || {
            let (screen, opens) = (screen.clone(), Arc::clone(&opens));
            link::connect(&key, model(pid), Arc::clone(&clock), move || {
                opens.fetch_add(1, Ordering::SeqCst);
                Ok(Opened {
                    hid: Box::new(screen),
                    lengths,
                    location: "mock".into(),
                })
            })
        })
    }

    /// The screen as `open` makes it, its firmware read.
    fn lcd(&self, pid: u16) -> CorsairLcd {
        let link = self.link(pid, Lengths::DESCRIBED);
        let mut lcd = CorsairLcd::on(link, Some("SN1".into()), self.bus.clock());
        lcd.read_firmware().unwrap();
        lcd
    }

    fn started(&self, pid: u16) -> CorsairLcd {
        let mut lcd = self.lcd(pid);
        lcd.start().unwrap();
        lcd
    }

    /// The XC7's LEDs on this rig's connection (the screen's, if it holds it).
    fn xc7(&self) -> xc7::Xc7Lighting {
        let info = DeviceInfo {
            id: "corsair_xc7:1b1c:0c42:SN1".into(),
            name: "XC7 ELITE LCD lighting".into(),
            vendor: VENDOR.into(),
            kind: DeviceKind::Cooler,
            driver: xc7::DRIVER.into(),
            location: "mock".into(),
            serial: Some("SN1".into()),
            firmware: None,
            product: None,
        };
        let key = self.key.clone();
        xc7::for_tests(
            info,
            self.connector(xc7::PID, Lengths::DESCRIBED),
            Box::new(move || link::existing(&key)),
        )
    }

    fn writes(&self) -> Vec<Vec<u8>> {
        self.screen.io.writes()
    }

    fn features(&self) -> Vec<Vec<u8>> {
        self.screen.io.features()
    }

    fn asked(&self) -> Vec<u8> {
        self.screen.asked.lock().unwrap().clone()
    }

    /// Queues the screen's answer to the next get-feature request.
    fn answer(&self, report: &[u8]) {
        self.screen.io.push_feature_reply(report.to_vec());
    }

    fn clear(&self) {
        self.screen.io.clear();
        self.screen.asked.lock().unwrap().clear();
    }

    fn advance(&self, d: Duration) {
        self.bus.clock().sleep(d);
    }

    fn now(&self) -> Instant {
        self.bus.clock().now()
    }
}

fn model(pid: u16) -> &'static Model {
    models::find(pid).unwrap()
}

/// A stand-in picture of `len` bytes, no byte zero.
fn data(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8 + 1).collect()
}

/// A 480 × 480 frame in four colours.
fn quadrants() -> Frame {
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let c = match (x < SIZE / 2, y < SIZE / 2) {
                (true, true) => [200, 30, 30],
                (false, true) => [30, 200, 30],
                (true, false) => [30, 30, 200],
                (false, false) => [220, 220, 220],
            };
            rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    Frame::from_rgba(SIZE, SIZE, rgba).unwrap()
}

/// A 480 × 480 frame of noise, the hardest picture to compress.
fn noise() -> Frame {
    let mut x: u32 = 0x1234_5678;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for _ in 0..SIZE * SIZE {
        for _ in 0..3 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            rgba.push(x as u8);
        }
        rgba.push(255);
    }
    Frame::from_rgba(SIZE, SIZE, rgba).unwrap()
}

/// The screen's JPEG of `frame`.
fn jpeg(frame: &Frame) -> Vec<u8> {
    encode_jpeg(frame, 90, Subsampling::S420, true).unwrap()
}

/// The pictures in `writes`, each put together from its pieces, whose headers are
/// checked on the way.
fn pictures(writes: &[Vec<u8>], family: u8) -> Vec<Vec<u8>> {
    let (mut out, mut picture, mut next) = (Vec::new(), Vec::new(), 0u8);
    for w in writes {
        assert_eq!(w.len(), OUTPUT_LEN);
        assert_eq!(w[..3], [OUTPUT, PIECE, family]);
        assert_eq!((w[4], w[5]), (next, 0));
        let n = usize::from(u16::from_le_bytes([w[6], w[7]]));
        picture.extend_from_slice(&w[HEADER..HEADER + n]);
        assert!(w[HEADER + n..].iter().all(|&b| b == 0));
        if w[3] == 1 {
            out.push(std::mem::take(&mut picture));
            next = 0;
        } else {
            assert_eq!((w[3], n), (0, PIECE_DATA));
            next += 1;
        }
    }
    assert!(picture.is_empty(), "a picture left open");
    out
}

/// An answer to get-feature `id`: `rest` from byte 1 on, zeros up to 33 bytes.
fn answer(id: u8, rest: &[u8]) -> Vec<u8> {
    let mut a = vec![0u8; ANSWER_LEN];
    a[0] = id;
    a[1..=rest.len()].copy_from_slice(rest);
    a
}

/// An answer to get-feature 05 with `text` from byte 6.
fn firmware_answer(text: &str) -> Vec<u8> {
    let mut a = answer(FIRMWARE, &[]);
    a[6..6 + text.len()].copy_from_slice(text.as_bytes());
    a
}

fn padded(bytes: &[u8], len: usize) -> Vec<u8> {
    let mut b = bytes.to_vec();
    b.resize(len, 0);
    b
}

fn send(gate: &mut Gate, report: Report) {
    gate.check(&report).unwrap();
    gate.record(&report, true);
}

// --- Golden packets (section 13) ------------------------------------------------

#[test]
fn golden_l1_a_2500_byte_picture_on_an_icue_link_lcd() {
    let picture = data(2500);
    let pieces = reports::pieces(0x01, &picture).unwrap();
    let headers: Vec<&[u8]> = pieces.iter().map(|p| &p[..HEADER]).collect();
    assert_eq!(
        headers,
        [
            &[0x02, 0x05, 0x01, 0x00, 0x00, 0x00, 0xF8, 0x03][..],
            &[0x02, 0x05, 0x01, 0x00, 0x01, 0x00, 0xF8, 0x03][..],
            &[0x02, 0x05, 0x01, 0x01, 0x02, 0x00, 0xD4, 0x01][..],
        ]
    );
    assert!(pieces.iter().all(|p| p.len() == 1024));
    assert_eq!(pieces[0][8..], picture[..1016]);
    assert_eq!(pieces[1][8..], picture[1016..2032]);
    assert_eq!(pieces[2][8..8 + 468], picture[2032..]);
    assert_eq!(pieces[2][8 + 468..], [0u8; 548]);

    // The same out of the driver for 0c4e, and nothing else.
    let rig = Rig::new();
    rig.link(0x0C4E, Lengths::DESCRIBED)
        .send_picture(&picture)
        .unwrap();
    assert_eq!(rig.writes(), pieces);
    assert!(rig.features().is_empty() && rig.asked().is_empty());
}

#[test]
fn golden_l2_the_same_picture_on_the_other_screens() {
    let picture = data(2500);
    let headers = |pid: u16| -> Vec<Vec<u8>> {
        let rig = Rig::new();
        rig.link(pid, Lengths::DESCRIBED)
            .send_picture(&picture)
            .unwrap();
        rig.writes().iter().map(|w| w[..HEADER].to_vec()).collect()
    };
    for pid in [0x0C33, 0x0C39, 0x0C42, 0x0C55, 0x0C57] {
        assert_eq!(
            headers(pid),
            [
                [0x02, 0x05, 0x00, 0x00, 0x00, 0x00, 0xF8, 0x03],
                [0x02, 0x05, 0x00, 0x00, 0x01, 0x00, 0xF8, 0x03],
                [0x02, 0x05, 0x00, 0x01, 0x02, 0x00, 0xD4, 0x01],
            ],
            "{pid:04x}"
        );
    }
    // The XD5 ELITE LCD is an iCUE LINK screen too.
    assert!(headers(0x0C43).iter().all(|h| h[2] == 0x01));
}

#[test]
fn golden_l3_every_screen_is_handed_back_at_stop() {
    for m in MODELS {
        let rig = Rig::new();
        let mut lcd = rig.started(m.pid);
        lcd.stop().unwrap();
        assert_eq!(
            rig.features(),
            [vec![0x03, 0x1E, 0x01, 0x01], vec![0x03, 0x1D, 0x00, 0x01]],
            "{}",
            m.name
        );
        // No backlight level after it (section 7.3), nothing else at all.
        assert!(rig.writes().is_empty());
        assert_eq!(lcd.mode(), Some(LcdMode::Device));
        // Stopped again: nothing more.
        lcd.stop().unwrap();
        assert_eq!(rig.features().len(), 2);
    }
}

#[test]
fn golden_l4_xc7_colours_all_31_leds_red() {
    let mut l4 = vec![0u8; 1024];
    l4[..3].copy_from_slice(&[0x02, 0x07, 0x1F]);
    for led in l4[3..96].chunks_exact_mut(3) {
        led.copy_from_slice(&[0xFF, 0x00, 0x00]);
    }
    assert_eq!(reports::leds(&[RED; 31]), l4);

    // Out of the LED device, which joins the screen's connection.
    let rig = Rig::new();
    let _screen = rig.lcd(xc7::PID);
    let mut leds = rig.xc7();
    leds.start().unwrap();
    leds.write_frame(&[RED; 31]).unwrap();
    assert_eq!(rig.writes(), [l4]);
    assert_eq!(
        rig.opens.load(Ordering::SeqCst),
        1,
        "joined, not opened again"
    );
}

#[test]
fn golden_l5_xc7_liquid_temperature() {
    let mut l5 = vec![0u8; 33];
    l5[..4].copy_from_slice(&[0x18, 0x00, 0x2C, 0x01]);
    assert_eq!(reports::liquid(&l5), Some(30.0));
    // Section 4.3's example (05 01 is 26.1 °C); the value is signed.
    assert_eq!(reports::liquid(&[0x18, 0x00, 0x05, 0x01]), Some(26.1));
    assert_eq!(reports::liquid(&[0x18, 0x00, 0xFF, 0xFF]), Some(-0.1));

    // Asked for at the screen's keepalive, shown as the coolant temperature.
    let rig = Rig::new();
    let mut lcd = rig.started(xc7::PID);
    rig.clear();
    rig.answer(&l5);
    lcd.keepalive().unwrap();
    assert_eq!(rig.asked(), [LIQUID]);
    assert_eq!(lcd.readings(), [(COOLANT.to_string(), 30.0)]);
}

// --- Limits (section 8) -----------------------------------------------------------

#[test]
fn a_picture_of_whole_pieces_is_closed_on_its_last_piece() {
    let pieces = reports::pieces(0x00, &data(2 * PIECE_DATA)).unwrap();
    assert_eq!(pieces.len(), 2);
    assert_eq!(
        pieces[0][..HEADER],
        [0x02, 0x05, 0x00, 0x00, 0x00, 0x00, 0xF8, 0x03]
    );
    assert_eq!(
        pieces[1][..HEADER],
        [0x02, 0x05, 0x00, 0x01, 0x01, 0x00, 0xF8, 0x03]
    );
    // One byte is one closed piece.
    let one = reports::pieces(0x01, &[0xAB]).unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(
        one[0][..9],
        [0x02, 0x05, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0xAB]
    );
}

#[test]
fn a_piece_number_never_passes_255() {
    assert_eq!(MAX_PICTURE, 260_096);
    let most = reports::pieces(0x00, &data(MAX_PICTURE)).unwrap();
    assert_eq!(most.len(), 256);
    assert_eq!(
        most[255][..HEADER],
        [0x02, 0x05, 0x00, 0x01, 0xFF, 0x00, 0xF8, 0x03]
    );
    assert!(most[..255].iter().all(|p| p[3] == 0));
    assert!(reports::pieces(0x00, &data(MAX_PICTURE + 1)).is_none());
    assert!(reports::pieces(0x00, &[]).is_none());

    // All 256 pass the gate in order and close the picture.
    let mut gate = Gate::new(model(0x0C33), Lengths::DESCRIBED);
    for p in &most {
        send(&mut gate, Report::Output(p.clone()));
    }
    assert!(!gate.mid_picture());
    // A piece 255 that isn't the last would need a 257th.
    let mut gate = Gate::new(model(0x0C33), Lengths::DESCRIBED);
    for p in &most[..255] {
        send(&mut gate, Report::Output(p.clone()));
    }
    let mut open_ended = most[255].clone();
    open_ended[3] = 0;
    assert!(gate.check(&Report::Output(open_ended)).is_err());

    // The driver refuses a picture of 257 pieces before sending anything.
    let rig = Rig::new();
    assert!(
        rig.link(0x0C33, Lengths::DESCRIBED)
            .send_picture(&data(MAX_PICTURE + 1))
            .is_err()
    );
    assert!(rig.writes().is_empty());
}

#[test]
fn a_picture_too_large_is_encoded_smaller_or_dropped() {
    let noise = noise();
    // Even noise fits in 256 pieces at the screens' settings.
    let fitted = JpegEncoder::new(JPEG).encode(&noise).unwrap();
    assert!(fitted.len() <= MAX_PICTURE, "{}", fitted.len());
    assert!(reports::pieces(0x00, &fitted).unwrap().len() <= 256);

    let size_at = |quality| {
        encode_jpeg(&noise, quality, Subsampling::S420, true)
            .unwrap()
            .len()
    };
    let (best, worst) = (size_at(90), size_at(5));
    let budget = |bytes| {
        JpegEncoder::new(JpegSettings {
            max_bytes: Some(bytes),
            ..JPEG
        })
    };
    // A picture too large at quality 90 goes out smaller, at a lower quality.
    let rig = Rig::new();
    let mut lcd = rig.started(0x0C33);
    lcd.jpeg = budget(best - 1);
    lcd.show_frame(&noise).unwrap();
    let sent = pictures(&rig.writes(), 0x00);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].len() < best);
    // One too large even at the lowest quality is dropped: nothing goes out.
    rig.clear();
    lcd.jpeg = budget(worst - 1);
    assert!(lcd.show_frame(&noise).is_err());
    assert!(rig.writes().is_empty());
    // A picture that fits still goes out.
    lcd.show_frame(&Frame::solid(SIZE, SIZE, [10, 20, 30]))
        .unwrap();
    assert_eq!(pictures(&rig.writes(), 0x00).len(), 1);
}

// --- The allow-list (section 11) --------------------------------------------------

#[test]
fn section_11_never_passes_the_gate() {
    let lengths = [
        Lengths::DESCRIBED,
        Lengths {
            settings: Some(64),
            ..Lengths::DESCRIBED
        },
    ];
    for lengths in lengths {
        let len = lengths.settings.unwrap();
        let feature = |b: &[u8]| Report::Feature(padded(b, len));
        for m in MODELS {
            let mut gate = Gate::new(m, lengths);
            for round in 0..2 {
                for v in 0..=255u8 {
                    for last in [0x00, 0x01] {
                        assert!(
                            gate.check(&feature(&[0x03, 0x0B, v, last])).is_err(),
                            "backlight {v:02X}"
                        );
                        assert!(
                            gate.check(&feature(&[0x03, 0x0C, v, last])).is_err(),
                            "rotation {v:02X}"
                        );
                    }
                    // Not as output reports either.
                    let out = Report::Output(padded(&[0x03, 0x0B, v, 0x01], OUTPUT_LEN));
                    assert!(gate.check(&out).is_err());
                }
                assert!(
                    gate.check(&feature(&[0x03, 0x19, 0x00, 0x01])).is_err(),
                    "power-off step"
                );
                // The NEXUS's hand-back isn't these screens'.
                assert!(gate.check(&feature(&[0x03, 0x0D, 0x01, 0x01])).is_err());
                assert!(gate.check(&feature(&[0x03, 0x01, 0x64, 0x01])).is_err());
                if round == 0 {
                    // Again right after the hand-back's first half.
                    send(&mut gate, feature(&HAND_BACK[0]));
                }
            }
        }
    }
}

#[test]
fn only_the_hand_back_passes_as_a_feature_report() {
    // The settings don't depend on the screen: one with family byte 01, and the XC7,
    // which may send the most.
    for pid in [0x0C4E, xc7::PID] {
        let fresh = Gate::new(model(pid), Lengths::DESCRIBED);
        let mut after_first = Gate::new(model(pid), Lengths::DESCRIBED);
        send(&mut after_first, Report::Feature(HAND_BACK[0].to_vec()));
        let (mut passed, mut passed_after) = (Vec::new(), Vec::new());
        for b1 in 0..=255u8 {
            for b2 in 0..=255u8 {
                for b3 in [0x00, 0x01] {
                    let r = Report::Feature(vec![0x03, b1, b2, b3]);
                    if fresh.check(&r).is_ok() {
                        passed.push(r.bytes().to_vec());
                    }
                    if after_first.check(&r).is_ok() {
                        passed_after.push(r.bytes().to_vec());
                    }
                }
            }
        }
        assert_eq!(passed, [HAND_BACK[0].to_vec()], "{pid:04x}");
        assert_eq!(
            passed_after,
            [HAND_BACK[1].to_vec(), HAND_BACK[0].to_vec()],
            "{pid:04x}"
        );
        // Other report ids, wrong lengths and trailing bytes don't pass.
        for id in (0..=255u8).filter(|&id| id != 0x03) {
            assert!(
                fresh
                    .check(&Report::Feature(vec![id, 0x1E, 0x01, 0x01]))
                    .is_err()
            );
        }
        assert!(
            fresh
                .check(&Report::Feature(vec![0x03, 0x1E, 0x01]))
                .is_err()
        );
        assert!(
            fresh
                .check(&Report::Feature(vec![0x03, 0x1E, 0x01, 0x01, 0x00]))
                .is_err()
        );
        let mut long = Gate::new(
            model(pid),
            Lengths {
                settings: Some(8),
                ..Lengths::DESCRIBED
            },
        );
        assert!(
            long.check(&Report::Feature(vec![0x03, 0x1E, 0x01, 0x01, 0, 0, 0, 1]))
                .is_err()
        );
        send(&mut long, Report::Feature(padded(&HAND_BACK[0], 8)));
        // Any other report between the halves ends the hand-back.
        let mut broken = Gate::new(model(pid), Lengths::DESCRIBED);
        send(&mut broken, Report::Feature(HAND_BACK[0].to_vec()));
        send(
            &mut broken,
            Report::Output(
                reports::pieces(model(pid).variant.family(), &[1])
                    .unwrap()
                    .remove(0),
            ),
        );
        assert!(
            broken
                .check(&Report::Feature(HAND_BACK[1].to_vec()))
                .is_err()
        );
    }
}

#[test]
fn only_pieces_and_the_xc7_colours_pass_as_output_reports() {
    for m in MODELS {
        let gate = Gate::new(m, Lengths::DESCRIBED);
        let family = m.variant.family();
        let piece = reports::pieces(family, &[0x55; 10]).unwrap().remove(0);
        let leds = reports::leds(&[RED; 31]);
        let ok = |r: &[u8]| gate.check(&Report::Output(r.to_vec())).is_ok();
        let changed = |base: &[u8], at: usize, v: u8| {
            let mut r = base.to_vec();
            r[at] = v;
            r
        };
        assert!(ok(&piece));
        assert_eq!(ok(&leds), m.variant.is_xc7(), "{}", m.name);
        for v in 0..=255u8 {
            assert_eq!(ok(&changed(&piece, 0, v)), v == OUTPUT, "report id {v:02X}");
            assert_eq!(ok(&changed(&leds, 0, v)), v == OUTPUT && m.variant.is_xc7());
            assert_eq!(ok(&changed(&piece, 1, v)), v == PIECE, "kind {v:02X}");
            assert_eq!(
                ok(&changed(&leds, 1, v)),
                v == LEDS && m.variant.is_xc7(),
                "kind {v:02X}"
            );
            assert_eq!(ok(&changed(&piece, 2, v)), v == family, "family {v:02X}");
            assert_eq!(
                ok(&changed(&leds, 2, v)),
                v == 0x1F && m.variant.is_xc7(),
                "LED count {v:02X}"
            );
            // 00 would leave a short piece open.
            assert_eq!(
                ok(&changed(&piece, 3, v)),
                v == 1,
                "last-piece flag {v:02X}"
            );
            assert_eq!(ok(&changed(&piece, 4, v)), v == 0, "piece number {v:02X}");
            assert_eq!(ok(&changed(&piece, 5, v)), v == 0, "byte 5 {v:02X}");
            // Anything after the data or the LEDs.
            assert_eq!(ok(&changed(&piece, HEADER + 10, v)), v == 0);
            assert_eq!(ok(&changed(&piece, OUTPUT_LEN - 1, v)), v == 0);
            assert_eq!(ok(&changed(&leds, 96, v)), v == 0 && m.variant.is_xc7());
        }
        // Data lengths: 0 and above 1016 never; a length that puts data past its end.
        for n in [0u16, 1017, 0xFFFF] {
            let mut r = piece.clone();
            r[6..8].copy_from_slice(&n.to_le_bytes());
            assert!(!ok(&r), "{n}");
        }
        let mut r = piece.clone();
        r[6..8].copy_from_slice(&9u16.to_le_bytes());
        assert!(!ok(&r));
        // Other lengths than the declared one.
        assert!(!ok(&piece[..OUTPUT_LEN - 1]));
        assert!(!ok(&padded(&piece, OUTPUT_LEN + 1)));
        // A screen that declares no picture report takes none.
        let blind = Gate::new(
            m,
            Lengths {
                output: None,
                ..Lengths::DESCRIBED
            },
        );
        assert!(blind.check(&Report::Output(piece.clone())).is_err());
    }
}

#[test]
fn nothing_but_pieces_while_a_picture_is_under_way() {
    let mut gate = Gate::new(model(xc7::PID), Lengths::DESCRIBED);
    let pieces = reports::pieces(0x00, &data(3000)).unwrap();
    send(&mut gate, Report::Output(pieces[0].clone()));
    assert!(gate.mid_picture());
    assert!(
        gate.check(&Report::Output(reports::leds(&[RED; 31])))
            .is_err()
    );
    assert!(gate.check(&Report::Feature(HAND_BACK[0].to_vec())).is_err());
    assert!(gate.check_read(LIQUID).is_err());
    assert!(gate.check_read(FIRMWARE).is_err());
    // Not the first piece again, nor one skipped.
    assert!(gate.check(&Report::Output(pieces[0].clone())).is_err());
    assert!(gate.check(&Report::Output(pieces[2].clone())).is_err());
    for p in &pieces[1..] {
        send(&mut gate, Report::Output(p.clone()));
    }
    assert!(!gate.mid_picture());
    assert!(
        gate.check(&Report::Output(reports::leds(&[RED; 31])))
            .is_ok()
    );
    assert!(gate.check_read(LIQUID).is_ok());
}

#[test]
fn a_failed_piece_ends_its_picture() {
    let mut gate = Gate::new(model(0x0C4E), Lengths::DESCRIBED);
    let pieces = reports::pieces(0x01, &data(3000)).unwrap();
    send(&mut gate, Report::Output(pieces[0].clone()));
    let second = Report::Output(pieces[1].clone());
    gate.check(&second).unwrap();
    gate.record(&second, false);
    assert!(!gate.mid_picture());
    // The next picture starts at piece 0 (open question 19).
    assert!(gate.check(&Report::Output(pieces[2].clone())).is_err());
    gate.check(&Report::Output(pieces[0].clone())).unwrap();
}

#[test]
fn reads_only_what_section_4_3_lists() {
    for m in MODELS {
        let gate = Gate::new(m, Lengths::DESCRIBED);
        for id in 0..=255u8 {
            let listed = (id == FIRMWARE && matches!(m.variant, Variant::Xc7 | Variant::Nautilus))
                || (id == LIQUID && m.variant == Variant::Xc7);
            assert_eq!(gate.check_read(id).is_ok(), listed, "{} {id:02X}", m.name);
        }
    }
    let gate = Gate::new(model(xc7::PID), Lengths::DESCRIBED);
    assert_eq!(
        (gate.check_read(FIRMWARE), gate.check_read(LIQUID)),
        (Ok(33), Ok(33))
    );
    // Not when the report descriptor doesn't declare them.
    let undeclared = Lengths {
        firmware: None,
        liquid: None,
        ..Lengths::DESCRIBED
    };
    let gate = Gate::new(model(xc7::PID), undeclared);
    assert!(gate.check_read(FIRMWARE).is_err() && gate.check_read(LIQUID).is_err());
}

#[test]
fn only_the_port_writes_and_the_gate_comes_first() {
    let sources = [
        ("mod.rs", include_str!("mod.rs")),
        ("link.rs", include_str!("link.rs")),
        ("gate.rs", include_str!("gate.rs")),
        ("reports.rs", include_str!("reports.rs")),
        ("models.rs", include_str!("models.rs")),
        ("xc7.rs", include_str!("xc7.rs")),
    ];
    let count =
        |needle: &str| -> usize { sources.iter().map(|(_, s)| s.matches(needle).count()).sum() };
    // One output write, one feature write and one feature read in the whole driver,
    // and no other way to the device.
    assert_eq!(count(".write("), 1);
    assert_eq!(count(".send_feature_report("), 1);
    assert_eq!(count(".get_feature_report("), 1);
    for other in [
        "read_timeout",
        "get_input_report",
        "send_output_report",
        "HidapiIo",
    ] {
        assert_eq!(count(other), 0, "{other}");
    }
    // They are in `Port::send` and `Port::read`, right after the gate.
    let port = sources[1].1;
    let body = |start: &str| {
        let at = port.find(start).unwrap();
        &port[at..at + port[at..].find("\n    }\n").unwrap()]
    };
    let send = body("    pub fn send(&mut self, report: Report)");
    let check = send.find("self.gate.check(&report)").unwrap();
    let write = send.find("self.hid.write(bytes)").unwrap();
    let feature = send.find("self.hid.send_feature_report(bytes)").unwrap();
    assert!(check < write && write < feature);
    assert_eq!(
        send[check..write].matches(';').count(),
        1,
        "nothing in between"
    );
    let read = body("    pub fn read(&mut self, id: u8)");
    assert!(
        read.find("self.gate.check_read(id)").unwrap()
            < read.find("self.hid.get_feature_report(").unwrap()
    );
    // The handle is used there only.
    assert_eq!(count("self.hid."), 3);
}

// --- Reply matching (sections 4.3 and 10) -----------------------------------------

#[test]
fn answers_count_only_as_the_report_asked_for() {
    // A firmware answer is no temperature, and the other way round.
    assert_eq!(reports::liquid(&firmware_answer("1.2.3")), None);
    assert_eq!(
        reports::firmware(&answer(LIQUID, &[0x00, 0x2C, 0x01])),
        None
    );
    // Too short.
    assert_eq!(reports::liquid(&[0x18, 0x00, 0x2C]), None);
    assert_eq!(reports::firmware(&[0x05, 0, 0, 0, 0, 0]), None);
    assert_eq!(reports::firmware(&firmware_answer("")), None);
    // The text ends at the first 00; only printable characters count.
    assert_eq!(
        reports::firmware(&firmware_answer("0.0.0.19")).as_deref(),
        Some("0.0.0.19")
    );
    let mut a = firmware_answer("1.0.5");
    a[13] = b'X';
    assert_eq!(reports::firmware(&a).as_deref(), Some("1.0.5"));
    a[8] = 0x07;
    assert_eq!(reports::firmware(&a).as_deref(), Some("1..5"));

    // An answer that isn't report 18h leaves the XC7 without a reading.
    let rig = Rig::new();
    let mut lcd = rig.started(xc7::PID);
    rig.answer(&firmware_answer("1.0"));
    lcd.keepalive().unwrap();
    assert!(lcd.readings().is_empty());
}

#[test]
fn the_firmware_is_read_at_open_where_section_4_3_lists_it() {
    for m in MODELS {
        let rig = Rig::new();
        rig.answer(&firmware_answer("0.0.0.19"));
        let mut lcd = rig.lcd(m.pid);
        if m.variant.reads_firmware() {
            assert_eq!(rig.asked(), [FIRMWARE], "{}", m.name);
            assert_eq!(lcd.info().firmware.as_deref(), Some("0.0.0.19"));
        } else {
            assert!(rig.asked().is_empty(), "{}", m.name);
            assert_eq!(lcd.info().firmware, None);
        }
        // Known once read: not asked for again at start.
        lcd.start().unwrap();
        assert!(rig.asked().len() <= 1);
        assert!(rig.writes().is_empty() && rig.features().is_empty());
    }
}

// --- The screens ------------------------------------------------------------------

#[test]
fn every_screen_shows_pictures_and_goes_back_to_its_own_display() {
    let frame = quadrants();
    let expected = jpeg(&frame);
    for m in MODELS {
        let rig = Rig::new();
        let mut lcd = rig.started(m.pid);
        let info = lcd.info().clone();
        assert_eq!(info.id, format!("corsair_lcd:1b1c:{:04x}:SN1", m.pid));
        assert_eq!(
            (info.width, info.height, info.shape),
            (480, 480, LcdShape::Round)
        );
        assert_eq!(
            (info.vendor.as_str(), info.name.as_str()),
            ("Corsair", m.name)
        );
        lcd.show_frame(&frame).unwrap();
        let sent = pictures(&rig.writes(), m.variant.family());
        assert_eq!(sent, std::slice::from_ref(&expected), "{}", m.name);
        let header = jpeg_info(&sent[0]).unwrap();
        assert!(header.baseline && header.jfif && !header.restart_markers);
        assert_eq!((header.width, header.height), (480, 480));
        assert_eq!(header.components, [(1, 2, 2), (2, 1, 1), (3, 1, 1)]);
        assert!(rig.features().is_empty());
        lcd.stop().unwrap();
        assert_eq!(rig.features(), HAND_BACK.map(|h| h.to_vec()));
    }
}

#[test]
fn capabilities_say_what_the_driver_does() {
    let rig = Rig::new();
    let lcd = rig.lcd(0x0C55);
    let caps = lcd.capabilities();
    let live = caps.live.clone().unwrap();
    assert_eq!(
        (live.max_fps, live.default_fps, live.format),
        (10.0, 10.0, FrameFormat::Jpeg)
    );
    assert!(caps.can_turn_off && caps.has_device_mode && caps.brightness);
    assert_eq!(caps.keepalive_ms, Some(500));
    assert!(caps.notes[0].starts_with("Experimental"));
    assert!(!caps.notes.iter().any(|n| n.contains("LEDs")));
    let rig = Rig::new();
    assert!(
        rig.lcd(xc7::PID)
            .capabilities()
            .notes
            .iter()
            .any(|n| n.contains("31 LEDs"))
    );
}

#[test]
fn frames_of_another_size_are_fitted() {
    let rig = Rig::new();
    let mut lcd = rig.started(0x0C39);
    let small = Frame::solid(240, 120, [90, 60, 30]);
    lcd.show_frame(&small).unwrap();
    assert_eq!(
        pictures(&rig.writes(), 0x00),
        [jpeg(&small.resized(SIZE, SIZE, Fit::Cover))]
    );
    // Not before start.
    let rig = Rig::new();
    let mut lcd = rig.lcd(0x0C39);
    assert!(lcd.show_frame(&small).is_err());
    assert!(rig.writes().is_empty());
}

#[test]
fn a_picture_goes_out_at_least_once_a_second() {
    let rig = Rig::new();
    let mut lcd = rig.started(0x0C4E);
    lcd.show_frame(&quadrants()).unwrap();
    let first = rig.writes();
    // The service calls the keepalive every 250 ms (half of 500).
    for _ in 0..2 {
        rig.advance(Duration::from_millis(250));
        lcd.keepalive().unwrap();
    }
    assert_eq!(rig.writes(), first, "not yet at 500 ms");
    rig.advance(Duration::from_millis(250));
    lcd.keepalive().unwrap();
    assert_eq!(
        rig.writes(),
        [first.clone(), first].concat(),
        "the same picture at 750 ms"
    );
    // Ten seconds of keepalives: never more than a second without a picture.
    let (mut last, mut count) = (rig.now(), rig.writes().len());
    for _ in 0..40 {
        rig.advance(Duration::from_millis(250));
        lcd.keepalive().unwrap();
        if rig.writes().len() > count {
            assert!(rig.now() - last <= Duration::from_secs(1));
            (last, count) = (rig.now(), rig.writes().len());
        }
        assert!(rig.now() - last < Duration::from_secs(1));
    }
    // In the screen's own display: the hand-back, then nothing.
    lcd.set_mode(&LcdMode::Device).unwrap();
    assert_eq!(rig.features(), HAND_BACK.map(|h| h.to_vec()));
    let n = rig.writes().len();
    for _ in 0..8 {
        rig.advance(Duration::from_millis(250));
        lcd.keepalive().unwrap();
    }
    assert_eq!(rig.writes().len(), n);
    // And back: the next frame takes over; no message before it (section 7.3).
    lcd.set_mode(&LcdMode::Live).unwrap();
    lcd.show_frame(&quadrants()).unwrap();
    assert_eq!(rig.features().len(), 2);
    assert_eq!(pictures(&rig.writes()[n..], 0x01).len(), 1);
}

#[test]
fn brightness_rotation_and_off_change_the_picture_never_the_screen() {
    let rig = Rig::new();
    let mut lcd = rig.started(0x0C33);
    let frame = quadrants();
    lcd.show_frame(&frame).unwrap();
    rig.clear();
    lcd.set_brightness(40).unwrap();
    assert!(rig.writes().is_empty(), "made at the next keepalive");
    rig.advance(Duration::from_millis(250));
    lcd.keepalive().unwrap();
    assert_eq!(pictures(&rig.writes(), 0x00), [jpeg(&frame.dimmed(40))]);

    rig.clear();
    lcd.set_option("rotation", &json!("90")).unwrap();
    assert_eq!(lcd.options()[0].value, "90");
    rig.advance(Duration::from_millis(250));
    lcd.keepalive().unwrap();
    assert_eq!(
        pictures(&rig.writes(), 0x00),
        [jpeg(&frame.rotated(90).dimmed(40))]
    );
    assert!(lcd.set_option("rotation", &json!("45")).is_err());
    assert!(lcd.set_option("backlight", &json!("50")).is_err());

    // Off is a black picture, sent again like any other.
    rig.clear();
    lcd.set_mode(&LcdMode::Off).unwrap();
    let black = jpeg(&Frame::solid(SIZE, SIZE, [0, 0, 0]));
    assert_eq!(pictures(&rig.writes(), 0x00), std::slice::from_ref(&black));
    for _ in 0..3 {
        rig.advance(Duration::from_millis(250));
        lcd.keepalive().unwrap();
    }
    assert_eq!(pictures(&rig.writes(), 0x00), [black.clone(), black]);

    // Live again: the last frame, still turned and dimmed.
    rig.clear();
    lcd.set_mode(&LcdMode::Live).unwrap();
    rig.advance(Duration::from_millis(250));
    lcd.keepalive().unwrap();
    assert_eq!(
        pictures(&rig.writes(), 0x00),
        [jpeg(&frame.rotated(90).dimmed(40))]
    );
    // Brightness 0 is black too.
    rig.clear();
    lcd.set_brightness(0).unwrap();
    rig.advance(Duration::from_millis(250));
    lcd.keepalive().unwrap();
    assert_eq!(
        pictures(&rig.writes(), 0x00),
        [jpeg(&Frame::solid(SIZE, SIZE, [0, 0, 0]))]
    );
    // None of it is a setting of the screen's own.
    assert!(rig.features().is_empty());
    assert!(
        lcd.set_mode(&LcdMode::BuiltinWallpaper { index: 0 })
            .is_err()
    );
}

// --- The XC7 ----------------------------------------------------------------------

#[test]
fn the_xc7_liquid_temperature_is_read_once_a_second() {
    let rig = Rig::new();
    let mut lcd = rig.started(xc7::PID);
    rig.clear();
    let tenths = |t: u16| answer(LIQUID, &[0x00, t as u8, (t >> 8) as u8]);
    rig.answer(&tenths(300));
    lcd.keepalive().unwrap();
    assert_eq!(rig.asked(), [LIQUID]);
    assert_eq!(lcd.readings(), [(COOLANT.to_string(), 30.0)]);
    rig.advance(Duration::from_millis(250));
    lcd.keepalive().unwrap();
    assert_eq!(rig.asked().len(), 1, "not again within a second");
    rig.advance(Duration::from_millis(750));
    rig.answer(&tenths(305));
    lcd.keepalive().unwrap();
    assert_eq!(rig.asked(), [LIQUID, LIQUID]);
    assert_eq!(lcd.readings(), [(COOLANT.to_string(), 30.5)]);
    // Values out of bounds are no reading; the last one stays while it is fresh.
    for t in [0, 1000, 0x8000] {
        rig.advance(Duration::from_secs(1));
        rig.answer(&tenths(t));
        lcd.keepalive().unwrap();
    }
    assert_eq!(rig.asked().len(), 5);
    assert_eq!(lcd.readings(), [(COOLANT.to_string(), 30.5)]);
    // No answer: logged, not an error.
    rig.advance(Duration::from_secs(1));
    lcd.keepalive().unwrap();
    // Older than five seconds: not shown.
    rig.advance(Duration::from_millis(1100));
    assert!(lcd.readings().is_empty());
}

#[test]
fn only_the_xc7_has_a_liquid_temperature_and_leds() {
    for m in MODELS.iter().filter(|m| !m.variant.is_xc7()) {
        let rig = Rig::new();
        let mut lcd = rig.started(m.pid);
        rig.clear();
        for _ in 0..3 {
            lcd.keepalive().unwrap();
            rig.advance(Duration::from_secs(1));
        }
        assert!(rig.asked().is_empty(), "{}", m.name);
        assert!(lcd.readings().is_empty());
        assert!(
            rig.link(m.pid, Lengths::DESCRIBED)
                .send_leds(&[RED; 31])
                .is_err()
        );
        assert!(rig.writes().is_empty());
    }
}

#[test]
fn the_xc7_leds_share_the_screen_connection() {
    let rig = Rig::new();
    let _screen = rig.started(xc7::PID);
    let mut leds = rig.xc7();
    let zone = &leds.zones()[0];
    assert_eq!(
        (leds.zones().len(), zone.led_count, &zone.layout),
        (1, LED_COUNT, &ZoneLayout::Ring)
    );
    assert_eq!(leds.total_leds(), 31);
    let caps = leds.capabilities();
    assert_eq!(caps.keepalive_ms, Some(1000));
    assert!(caps.notes[0].starts_with("Experimental"));

    // Nothing is sent before it starts.
    assert!(leds.write_frame(&[RED; 31]).is_err());
    leds.start().unwrap();
    assert_eq!(
        rig.opens.load(Ordering::SeqCst),
        1,
        "joined, not opened again"
    );
    rig.clear();
    // Red, green and blue per LED, in order.
    let colours: Vec<Rgb> = (0..31u8).map(|i| Rgb::new(i, 100 + i, 200 + i)).collect();
    leds.write_frame(&colours).unwrap();
    let sent = rig.writes();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0][..3], [0x02, 0x07, 0x1F]);
    for (i, c) in colours.iter().enumerate() {
        assert_eq!(sent[0][3 + 3 * i..6 + 3 * i], [c.r, c.g, c.b]);
    }
    assert!(sent[0][96..].iter().all(|&b| b == 0));
    // The keepalive sends the same colours again.
    leds.keepalive().unwrap();
    assert_eq!(rig.writes(), [sent[0].clone(), sent[0].clone()]);
    // Fewer colours than LEDs: the rest black.
    assert_eq!(reports::leds(&[RED])[6..96], [0u8; 90]);
    // At stop nothing is sent.
    rig.clear();
    leds.stop().unwrap();
    assert!(rig.writes().is_empty() && rig.features().is_empty());
}

#[test]
fn the_xc7_sensor_is_the_liquid_temperature_without_asking_again() {
    let rig = Rig::new();
    let mut screen = rig.started(xc7::PID);
    let mut leds = rig.xc7();
    assert!(leds.sensor_readings().is_empty());
    // Stopped LEDs with the screen running: the screen's reading.
    rig.answer(&answer(LIQUID, &[0x00, 0x2C, 0x01]));
    screen.keepalive().unwrap();
    let asked = rig.asked().len();
    let readings = leds.sensor_readings();
    assert_eq!(rig.asked().len(), asked, "no I/O for a sensor reading");
    assert_eq!(readings.len(), 1);
    let r = &readings[0];
    assert_eq!(r.id, "corsair_xc7:1b1c:0c42:SN1/liquid");
    assert_eq!(
        (r.kind, r.label.as_str(), r.value, r.unit.as_str()),
        (SensorKind::Temperature, "Liquid", 30.0, "°C")
    );
    assert_eq!(r.hardware, "XC7 ELITE LCD");
    // Without the screen, running LEDs ask for it themselves, at most once a second.
    screen.stop().unwrap();
    drop(screen);
    leds.start().unwrap();
    rig.answer(&answer(LIQUID, &[0x00, 0x36, 0x01]));
    leds.write_frame(&[RED; 31]).unwrap();
    leds.keepalive().unwrap();
    assert_eq!(rig.asked().iter().filter(|&&id| id == LIQUID).count(), 2);
    assert_eq!(leds.sensor_readings()[0].value, 31.0);
}

#[test]
fn led_colours_never_go_between_two_pieces_of_a_picture() {
    let rig = Rig::new();
    let link = rig.link(xc7::PID, Lengths::DESCRIBED);
    let screen = link.clone();
    let sender = std::thread::spawn(move || {
        for _ in 0..20 {
            screen.send_picture(&data(5000)).unwrap();
        }
    });
    for _ in 0..50 {
        link.send_leds(&[RED; 31]).unwrap();
        std::thread::yield_now();
    }
    sender.join().unwrap();
    let writes = rig.writes();
    assert_eq!(writes.len(), 20 * 5 + 50);
    let mut in_picture = false;
    for w in &writes {
        match w[1] {
            PIECE => in_picture = w[3] == 0,
            LEDS => assert!(!in_picture, "LED colours inside a picture"),
            other => panic!("report kind {other:02X}"),
        }
    }
}

// --- Opening ----------------------------------------------------------------------

/// A report descriptor as a screen's might be (its usage pages aren't known; open
/// question 3): output report 02 of `output` bytes after the id, feature report 03
/// of `settings`, 05 and 18h of 32.
fn descriptor(output: u16, settings: u8) -> Vec<u8> {
    let mut d = vec![
        0x06, 0x00, 0xFF, // usage page FF00
        0x09, 0x01, // usage 01
        0xA1, 0x01, // application collection
        0x15, 0x00, // logical minimum 0
        0x26, 0xFF, 0x00, // logical maximum 255
        0x75, 0x08, // report size 8
        0x85, 0x02, 0x09, 0x02, 0x96, // report 02, count
    ];
    d.extend_from_slice(&output.to_le_bytes());
    d.extend_from_slice(&[0x91, 0x02]); // output
    d.extend_from_slice(&[0x85, 0x03, 0x09, 0x03, 0x95, settings, 0xB1, 0x02]);
    d.extend_from_slice(&[0x85, 0x05, 0x09, 0x05, 0x95, 0x20, 0xB1, 0x02]);
    d.extend_from_slice(&[0x85, 0x18, 0x09, 0x18, 0x95, 0x20, 0xB1, 0x02]);
    d.push(0xC0);
    d
}

#[test]
fn report_lengths_come_from_the_report_descriptor() {
    assert_eq!(
        Lengths::from_descriptor(&descriptor(1023, 3)).unwrap(),
        Lengths::DESCRIBED
    );
    let long = Lengths::from_descriptor(&descriptor(1023, 63)).unwrap();
    assert_eq!(
        long,
        Lengths {
            settings: Some(64),
            ..Lengths::DESCRIBED
        }
    );
    // An output report 02 too short for a piece: no pictures here.
    assert_eq!(
        Lengths::from_descriptor(&descriptor(63, 3)).unwrap().output,
        None
    );
    // A feature report 03 too short for the hand-back: none.
    assert_eq!(
        Lengths::from_descriptor(&descriptor(1023, 2))
            .unwrap()
            .settings,
        None
    );
    let nothing = Lengths {
        output: None,
        settings: None,
        firmware: None,
        liquid: None,
    };
    assert_eq!(Lengths::from_descriptor(&[]).unwrap(), nothing);

    // The hand-back padded to the declared length.
    let rig = Rig::new();
    let mut lcd = CorsairLcd::on(rig.link(0x0C4E, long), None, rig.bus.clock());
    lcd.start().unwrap();
    lcd.stop().unwrap();
    assert_eq!(rig.features(), HAND_BACK.map(|h| padded(&h, 64)));
    // Pieces padded to a longer output report.
    let rig = Rig::new();
    let wide = Lengths {
        output: Some(1100),
        ..Lengths::DESCRIBED
    };
    rig.link(0x0C4E, wide).send_picture(&data(10)).unwrap();
    let w = &rig.writes()[0];
    assert_eq!(w.len(), 1100);
    assert!(w[HEADER + 10..].iter().all(|&b| b == 0));
    // No feature report 03 declared: no hand-back, and the stop says so.
    let rig = Rig::new();
    let none = Lengths {
        settings: None,
        ..Lengths::DESCRIBED
    };
    let mut lcd = CorsairLcd::on(rig.link(0x0C4E, none), None, rig.bus.clock());
    lcd.start().unwrap();
    assert!(lcd.stop().is_err());
    assert!(rig.features().is_empty());
}

#[test]
fn the_interface_that_declares_the_pictures_is_opened() {
    let pictures: Result<Lengths, String> = Ok(Lengths::DESCRIBED);
    let long = Lengths {
        settings: Some(64),
        ..Lengths::DESCRIBED
    };
    let other: Result<Lengths, String> = Ok(Lengths {
        output: None,
        ..Lengths::DESCRIBED
    });
    let unread: Result<Lengths, String> = Err("no descriptor".into());
    assert_eq!(
        pick(&[other.clone(), pictures.clone()]),
        Some((1, Lengths::DESCRIBED))
    );
    assert_eq!(pick(&[unread.clone(), Ok(long)]), Some((1, long)));
    // No descriptor tells: the first unread one, with the lengths of section 4.3.
    assert_eq!(
        pick(&[other.clone(), unread.clone()]),
        Some((1, Lengths::DESCRIBED))
    );
    assert_eq!(
        pick(std::slice::from_ref(&unread)),
        Some((0, Lengths::DESCRIBED))
    );
    // Every descriptor read, none with pictures: nothing to open.
    assert_eq!(pick(&[other.clone(), other]), None);
    assert_eq!(pick(&[]), None);
}

#[test]
fn the_table_is_section_2_3_without_the_nexus() {
    let ids: Vec<u16> = SUPPORTED.iter().map(|e| e.pid).collect();
    assert_eq!(
        ids,
        [0x0C4E, 0x0C43, 0x0C33, 0x0C39, 0x0C42, 0x0C55, 0x0C57]
    );
    assert_eq!(SUPPORTED.len(), MODELS.len());
    for (e, m) in SUPPORTED.iter().zip(MODELS) {
        assert_eq!((e.vid, e.pid, e.name), (VID, m.pid, m.name));
        assert_eq!(
            (
                e.driver,
                e.vendor,
                e.hid_interface,
                e.usb_bulk,
                e.experimental
            ),
            (DRIVER, "Corsair", Some(0), false, true)
        );
        assert_eq!(models::find(e.pid), Some(m));
    }
    assert!(!ids.contains(&NEXUS));
    assert_eq!(models::find(NEXUS), None);
    assert_eq!(NEVER.len(), 26);
    for &pid in NEVER {
        assert!(!ids.contains(&pid));
        assert_eq!(models::find(pid), None, "{pid:04x}");
    }
    // Variants and family bytes as sections 2.3 and 4.3 give them.
    let variants: Vec<Variant> = MODELS.iter().map(|m| m.variant).collect();
    use Variant::{Elite, Link as L, Nautilus, Xc7};
    assert_eq!(variants, [L, L, Elite, Elite, Xc7, Nautilus, Nautilus]);
    assert_eq!(L.family(), 0x01);
    assert!([Elite, Xc7, Nautilus].iter().all(|v| v.family() == 0x00));
    // The LEDs are the XC7's, on the screen's interface.
    let l = &xc7::SUPPORTED[0];
    assert_eq!(xc7::SUPPORTED.len(), 1);
    assert_eq!(
        (l.driver, l.vid, l.pid, l.hid_interface, l.experimental),
        (xc7::DRIVER, VID, xc7::PID, Some(0), true)
    );
}

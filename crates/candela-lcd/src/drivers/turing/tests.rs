use super::*;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

/// A port that records what is written and answers commands from a script:
/// a write that starts with a scripted byte makes its next answer readable.
#[derive(Clone, Default)]
struct Recorder {
    written: Arc<Mutex<Vec<Vec<u8>>>>,
    script: Arc<Mutex<HashMap<u8, VecDeque<Vec<u8>>>>>,
    readable: Arc<Mutex<VecDeque<Vec<u8>>>>,
    /// Writes that go through before one fails.
    fail_after: Arc<Mutex<Option<usize>>>,
}

impl Recorder {
    /// The screen answers the next command that starts with `cmd` with `r`.
    fn on(&self, cmd: u8, r: &[u8]) {
        self.script.lock().unwrap().entry(cmd).or_default().push_back(r.to_vec());
    }
    fn take(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.written.lock().unwrap())
    }
}

impl SerialIo for Recorder {
    fn write_all(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.written.lock().unwrap().push(data.to_vec());
        let mut fail = self.fail_after.lock().unwrap();
        match *fail {
            Some(0) => {
                *fail = None;
                return Err(DeviceError::Timeout);
            }
            Some(n) => *fail = Some(n - 1),
            None => {}
        }
        if let Some(r) = self.script.lock().unwrap().get_mut(&data[0]).and_then(VecDeque::pop_front) {
            self.readable.lock().unwrap().push_back(r);
        }
        Ok(())
    }
    fn read(&mut self, buf: &mut [u8], _timeout: Duration) -> DeviceResult<usize> {
        let Some(r) = self.readable.lock().unwrap().pop_front() else {
            return Ok(0);
        };
        buf[..r.len()].copy_from_slice(&r);
        Ok(r.len())
    }
}

fn port(vid: u16, pid: u16, serial: Option<&str>) -> PortInfo {
    PortInfo { path: "/dev/ttyACM0".into(), vid, pid, serial: serial.map(String::from) }
}

fn screen(rec: &Recorder, p: &PortInfo) -> TuringScreen {
    TuringScreen::new(Box::new(rec.clone()), p, match_port(p).unwrap()).unwrap()
}

/// A frame of one colour with one other pixel.
fn frame(w: u32, h: u32, dot: Option<(u32, u32, [u8; 3])>) -> Frame {
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for px in rgba.chunks_mut(4) {
        px.copy_from_slice(&[8, 20, 32, 255]);
    }
    if let Some((x, y, c)) = dot {
        let o = ((y * w + x) * 4) as usize;
        rgba[o..o + 3].copy_from_slice(&c);
    }
    Frame::from_rgba(w, h, rgba).unwrap()
}

#[test]
fn only_known_ids_with_their_serial_numbers_are_screens() {
    assert_eq!(match_port(&port(0x1a86, 0x5722, Some("USB35INCHIPS"))).unwrap().revision, Revision::A);
    assert_eq!(match_port(&port(0x1a86, 0x5722, Some("USB35INCHIPSV2"))).unwrap().revision, Revision::A);
    assert_eq!(match_port(&port(0x1a86, 0x5722, Some("2017-2-25"))).unwrap().revision, Revision::B);
    let c = match_port(&port(0x0525, 0xa4a7, Some("20080411"))).unwrap();
    assert!(c.revision == Revision::C && !c.asleep);
    assert!(match_port(&port(0x1a86, 0xca50, Some("CT50INCH"))).unwrap().asleep);
    // The same ids with another serial number, or none, are someone else's.
    assert!(match_port(&port(0x1a86, 0x5722, Some("SOMETHING"))).is_none());
    assert!(match_port(&port(0x1a86, 0x5722, None)).is_none());
    // A Linux board in USB gadget mode uses these ids too.
    assert!(match_port(&port(0x0525, 0xa4a7, None)).is_none());
    assert!(match_port(&port(0x0525, 0xa4a7, Some("0123"))).is_none());
    // A plain CH340 adapter.
    assert!(match_port(&port(0x1a86, 0x7523, Some("USB35INCHIPS"))).is_none());
    for e in SUPPORTED {
        assert!(e.lcd.experimental && !e.serials.is_empty(), "{}", e.lcd.name);
    }
}

#[test]
fn revision_a_sends_the_box_around_what_changed() {
    let rec = Recorder::default();
    let mut s = screen(&rec, &port(0x1a86, 0x5722, Some("USB35INCHIPS")));
    assert!(rec.take().is_empty(), "nothing is written before start");
    assert_eq!((s.info().width, s.info().height), (320, 480));
    s.set_brightness(25).unwrap();
    s.start().unwrap();
    let w = rec.take();
    assert_eq!(w[0], rev_a::orientation(0, 320, 480).to_vec());
    assert_eq!(w[1], rev_a::command(rev_a::SCREEN_ON, 0, 0, 0, 0).to_vec());
    assert_eq!(w[2], rev_a::brightness(25).to_vec());

    s.show_frame(&frame(320, 480, None)).unwrap();
    let w = rec.take();
    assert_eq!(w.len(), 1);
    assert_eq!(w[0][..6], rev_a::bitmap(0, 0, 320, 480), "the first picture is sent whole");
    assert_eq!(w[0].len(), 6 + 320 * 480 * 2);
    assert_eq!(w[0][6..8], rgb565_at([8, 20, 32], 0, 0).to_le_bytes());

    s.show_frame(&frame(320, 480, None)).unwrap();
    assert!(rec.take().is_empty(), "an unchanged picture sends nothing");
    s.show_frame(&frame(320, 480, Some((100, 200, [255, 0, 0])))).unwrap();
    let w = rec.take();
    assert_eq!(w[0], [rev_a::bitmap(100, 200, 1, 1).to_vec(), vec![0x00, 0xf8]].concat());

    s.stop().unwrap();
    assert_eq!(rec.take(), [rev_a::command(rev_a::SCREEN_OFF, 0, 0, 0, 0).to_vec()]);
    assert!(s.show_frame(&frame(480, 320, None)).is_err(), "a frame of another size is refused");
}

#[test]
fn revision_b_asks_its_model_and_sends_big_endian_pixels() {
    let rec = Recorder::default();
    rec.on(0xca, &[0xca, b'H', b'E', b'L', b'L', b'O', 0x0a, 0x11, 0x00, 0xca]);
    let mut s = screen(&rec, &port(0x1a86, 0x5722, Some("2017-2-25")));
    assert_eq!(rec.take(), [rev_b::hello().to_vec()]);
    s.start().unwrap();
    assert_eq!(rec.take(), [rev_b::orientation(false).to_vec()]);
    s.set_brightness(25).unwrap();
    assert_eq!(rec.take(), [rev_b::command(rev_b::SET_BRIGHTNESS, &[63]).to_vec()], "a dimmable model");
    s.show_frame(&frame(320, 480, Some((0, 0, [255, 0, 0])))).unwrap();
    let w = rec.take();
    assert_eq!(w[0][..10], rev_b::bitmap(0, 0, 320, 480));
    assert_eq!(w[0][10..14], [0xf8, 0x00, 0x08, 0xa4], "red, then the background (RGB565 big-endian)");
    s.set_mode(&LcdMode::Off).unwrap();
    assert_eq!(rec.take(), [rev_b::command(rev_b::SET_BRIGHTNESS, &[0]).to_vec()]);
    s.set_mode(&LcdMode::Live).unwrap();
    assert_eq!(rec.take(), [rev_b::command(rev_b::SET_BRIGHTNESS, &[63]).to_vec()]);
    // Letting go leaves it black.
    s.stop().unwrap();
    let w = rec.take();
    assert_eq!(w[0][..10], rev_b::bitmap(0, 0, 320, 480));
    assert!(w[0][10..].iter().all(|&b| b == 0));
}

#[test]
fn revision_c_sends_runs_of_changed_pixels_and_asks_how_it_went() {
    let rec = Recorder::default();
    rec.on(rev_c::HELLO, b"chs_5inch.dev1_rom1.87\0");
    let mut s = screen(&rec, &port(0x1d6b, 0x0121, Some("20080411")));
    assert_eq!(rec.take(), [rev_c::hello()]);
    assert_eq!((s.info().width, s.info().height, s.info().name.as_str()), (800, 480, "Turing Smart Screen 5″"));
    assert_eq!(s.info().firmware.as_deref(), Some("ROM 87"));
    rec.on(rev_c::STOP_MEDIA, b"media_stop");
    s.start().unwrap();
    let w = rec.take();
    assert_eq!(w.iter().map(|m| m[0]).collect::<Vec<_>>(), [rev_c::STOP_VIDEO, rev_c::STOP_MEDIA, rev_c::PRE_UPDATE]);

    // The first picture goes whole, in several updates, each followed by the
    // status query.
    for _ in 0..64 {
        rec.on(rev_c::QUERY_STATUS, b"needReSend:0|renderCnt:1");
    }
    s.show_frame(&frame(800, 480, None)).unwrap();
    let w = rec.take();
    let updates: Vec<&Vec<u8>> = w.iter().filter(|m| m[0] == rev_c::UPDATE).collect();
    assert!(updates.len() > 10, "{} updates", updates.len());
    assert_eq!(w.iter().filter(|m| m[0] == rev_c::QUERY_STATUS).count(), updates.len());
    assert!(w.iter().all(|m| m.len() % 250 == 0));
    let pixels: usize = updates.iter().map(|m| m.len()).sum();
    assert!(pixels > 800 * 480 * 3, "every pixel is sent");

    // Then only the pixel that changed, once more when the screen asks for it.
    rec.script.lock().unwrap().clear();
    rec.on(rev_c::QUERY_STATUS, b"needReSend:1|renderCnt:2");
    rec.on(rev_c::QUERY_STATUS, b"needReSend:0|renderCnt:3");
    s.show_frame(&frame(800, 480, Some((10, 20, [255, 0, 0])))).unwrap();
    let w = rec.take();
    assert_eq!(w.len(), 4, "update, query, the update again, query");
    assert_eq!(w[0], w[2]);
    let data: Vec<u8> = w[0].chunks(250).flat_map(|b| b[..249].to_vec()).collect();
    assert_eq!(data[14..20], [0x80, 0x3e, 0x8a, 0x00, 0x00, 0xff], "one red pixel at 20 × 800 + 10");
    assert_eq!(data[20..22], [0xef, 0x69]);
}

#[test]
fn after_a_cut_off_picture_the_port_counts_as_gone_and_the_next_picture_is_whole() {
    let rec = Recorder::default();
    let mut s = screen(&rec, &port(0x1a86, 0x5722, Some("USB35INCHIPS")));
    s.start().unwrap();
    s.show_frame(&frame(320, 480, None)).unwrap();
    rec.take();
    let dot = frame(320, 480, Some((100, 200, [255, 0, 0])));
    *rec.fail_after.lock().unwrap() = Some(0);
    assert!(matches!(s.show_frame(&dot), Err(DeviceError::Disconnected)));
    rec.take();
    s.show_frame(&dot).unwrap();
    assert_eq!(rec.take()[0][..6], rev_a::bitmap(0, 0, 320, 480));

    // Revision C: the update got out, its status query didn't.
    let rec = Recorder::default();
    rec.on(rev_c::HELLO, b"chs_5inch.dev1_rom1.87\0");
    let mut s = screen(&rec, &port(0x1d6b, 0x0121, Some("20080411")));
    for _ in 0..64 {
        rec.on(rev_c::QUERY_STATUS, b"needReSend:0|renderCnt:1");
    }
    s.show_frame(&frame(800, 480, None)).unwrap();
    *rec.fail_after.lock().unwrap() = Some(1);
    let dot = frame(800, 480, Some((10, 20, [255, 0, 0])));
    assert!(matches!(s.show_frame(&dot), Err(DeviceError::Disconnected)));
    assert!(s.shown.is_none());
    // A setting that fails says so too.
    *rec.fail_after.lock().unwrap() = Some(0);
    s.started = true;
    assert!(matches!(s.set_brightness(50), Err(DeviceError::Disconnected)));
}

#[test]
fn turned_pictures_reach_the_panel_the_right_way_round() {
    let rec = Recorder::default();
    let mut s = screen(&rec, &port(0x1a86, 0x5722, Some("USB35INCHIPS")));
    assert_eq!(s.options()[0].value, serde_json::json!("0"));
    s.set_option("turn", &serde_json::json!("90")).unwrap();
    assert_eq!((s.info().width, s.info().height), (480, 320), "pictures are drawn on their side");
    // The rendered picture's top-left pixel is the panel's top-right one when turned
    // a quarter clockwise.
    let f = frame(480, 320, Some((0, 0, [255, 0, 0])));
    let panel = s.to_panel(&f);
    let at = |x: usize, y: usize| panel[(y * 320 + x) * 3..(y * 320 + x) * 3 + 3].to_vec();
    assert_eq!(at(319, 0), [255, 0, 0]);
    assert_eq!(at(0, 0), [8, 20, 32]);
    s.set_option("turn", &serde_json::json!("180")).unwrap();
    let f = frame(320, 480, Some((0, 0, [255, 0, 0])));
    let panel = s.to_panel(&f);
    assert_eq!(panel[(479 * 320 + 319) * 3], 255, "upside down: the last pixel");
    s.set_option("turn", &serde_json::json!("270")).unwrap();
    let panel = s.to_panel(&frame(480, 320, Some((0, 0, [255, 0, 0]))));
    assert_eq!(panel[(479 * 320) * 3], 255, "a quarter anticlockwise: the bottom-left pixel");
    assert!(s.set_option("turn", &serde_json::json!("45")).is_err());
    assert!(s.set_option("speed", &serde_json::json!(1)).is_err());
}

#[test]
fn changes_are_found_as_boxes_and_runs() {
    let w = 8;
    let old = vec![0u8; w * 4 * 3];
    let mut now = old.clone();
    for x in [1usize, 3, 4, 7] {
        now[(2 * w + x) * 3] = 9;
    }
    assert_eq!(changed_box(Some(&old), &now, w), Some((1, 2, 7, 2)));
    assert_eq!(changed_box(Some(&old), &old, w), None);
    assert_eq!(changed_box(None, &old, w), Some((0, 0, 7, 3)));
    // Pixels 1 and 3 join over the one between; 7 is two away from 4.
    assert_eq!(changed_runs(Some(&old), &now, w), [(2 * w + 1, 4), (2 * w + 7, 1)]);
    assert_eq!(changed_runs(None, &old, w), [(0, 8), (8, 8), (16, 8), (24, 8)]);
    assert!(changed_runs(Some(&old), &old, w).is_empty());
}

//! The driver against a disk that plays the screen and holds the driver to the rules:
//! nothing is written to it before it has proved what it is.

use super::gate::{RESET, Report};
use super::*;
use crate::transport::mock::MockBus;
use serde_json::json;
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

/// The codes the description has, with the size and the pieces of their pictures.
const CODES: [(u8, (u32, u32), &[usize]); 5] = [
    (0x24, (240, 240), &[57_600, 57_600]),
    (0x32, (320, 240), &[57_600, 57_600, 38_400]),
    (0x33, (320, 240), &[57_600, 57_600, 38_400]),
    (0x64, (320, 320), &[65_536, 65_536, 65_536, 8_192]),
    (0x65, (320, 320), &[65_536, 65_536, 65_536, 8_192]),
];

/// Golden packet 17.
const INQUIRY: &str = "12 00 00 00 24 00";
const POLL: &str = "F5 00 00 00 00 00 00 00 00 00 00 00 00 E1 00 00";
const BEGIN: &str = "F5 01 00 00 00 00 00 00 00 00 00 00 00 E1 00 00";
const PIECES: [&str; 3] = [
    "F5 01 01 00 00 00 00 00 00 00 00 00 00 E1 00 00",
    "F5 01 01 01 00 00 00 00 00 00 00 00 00 E1 00 00",
    "F5 01 01 02 00 00 00 00 00 00 00 00 00 96 00 00",
];

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

/// A command block that reached the disk.
#[derive(Clone, Debug)]
struct Sent {
    at: Duration,
    block: Vec<u8>,
    /// What was written with it.
    data: Vec<u8>,
}

struct State {
    inquiry: [u8; INQUIRY_LEN],
    /// The first bytes of the answers to the poll; the last one stays.
    polls: VecDeque<[u8; 8]>,
    /// What the system reports after each poll.
    poll_ends: Report,
    /// Polls whose answer comes; none does after them.
    heard: usize,
    /// Looks that find no disk yet.
    missing: u32,
    /// Commands that go well until one fails.
    good: usize,
    sent: Vec<Sent>,
    /// Disks opened so far, and those not closed yet.
    opened: u32,
    open: u32,
}

/// A screen on a USB port. Clones are the same screen.
#[derive(Clone)]
struct Fake {
    state: Arc<Mutex<State>>,
    bus: MockBus,
}

impl Fake {
    fn new(code: u8) -> Self {
        let mut inquiry = [b' '; INQUIRY_LEN];
        inquiry[..8].copy_from_slice(&[0x00, 0x80, 0x00, 0x01, 0x1F, 0, 0, 0]);
        inquiry[8..14].copy_from_slice(b"USBLCD");
        Self {
            state: Arc::new(Mutex::new(State {
                inquiry,
                polls: VecDeque::from([[code, 0, 0, 0, 0, 0, 0, 0]]),
                poll_ends: Report {
                    way: RESET,
                    ..Default::default()
                },
                heard: usize::MAX,
                missing: 0,
                good: usize::MAX,
                sent: Vec::new(),
                opened: 0,
                open: 0,
            })),
            bus: MockBus::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn driver(&self) -> ThermalrightDiskLcd {
        let info = LcdInfo {
            id: "test".into(),
            name: "test".into(),
            vendor: "Thermalright".into(),
            driver: DRIVER.into(),
            location: "usb 1-4".into(),
            serial: None,
            firmware: None,
            width: 0,
            height: 0,
            shape: LcdShape::Rectangle,
        };
        let me = self.clone();
        let open = move || {
            let mut s = me.state();
            if s.missing > 0 {
                s.missing -= 1;
                return Ok(None);
            }
            s.opened += 1;
            s.open += 1;
            Ok(Some(Box::new(FakeDisk {
                screen: me.clone(),
                asked: 0,
                named: false,
                next: None,
            }) as Box<dyn Disk>))
        };
        ThermalrightDiskLcd::new(info, Box::new(open), self.bus.clock())
    }

    /// Started, with what that sent forgotten.
    fn started(&self) -> ThermalrightDiskLcd {
        let mut d = self.driver();
        d.start().unwrap();
        self.state().sent.clear();
        d
    }

    fn blocks(&self) -> Vec<Vec<u8>> {
        self.state().sent.iter().map(|s| s.block.clone()).collect()
    }

    /// Disks opened so far, and those still open.
    fn opened(&self) -> (u32, u32) {
        let s = self.state();
        (s.opened, s.open)
    }
}

/// One opening of the screen's disk.
struct FakeDisk {
    screen: Fake,
    /// Inquiries answered.
    asked: u32,
    /// It named a known screen in its last answer to the poll.
    named: bool,
    /// The piece that must come next, once a begin came.
    next: Option<usize>,
}

impl Drop for FakeDisk {
    fn drop(&mut self) {
        self.screen.state().open -= 1;
    }
}

impl Disk for FakeDisk {
    fn run(&mut self, mut block: Block<'_>) -> DeviceResult<()> {
        let screen = self.screen.clone();
        let mut s = screen.state();
        let bytes = block.bytes().to_vec();
        let reads = block.reads();
        s.sent.push(Sent {
            at: screen.bus.elapsed(),
            block: bytes.clone(),
            data: if reads {
                Vec::new()
            } else {
                block.data().to_vec()
            },
        });
        if s.good == 0 {
            return Err(DeviceError::Io("refused with status 02".into()));
        }
        s.good -= 1;
        let len = block.data().len();
        if bytes.len() == 16 {
            assert_eq!(bytes[12..], (len as u32).to_le_bytes(), "the length");
        }
        match (bytes[0], bytes[1], bytes[2]) {
            (0x12, ..) => {
                assert!(reads && self.next.is_none());
                self.asked += 1;
                block.data().copy_from_slice(&s.inquiry);
            }
            (0xF5, 0, 0) => {
                assert!(reads && self.asked == 1 && self.next.is_none());
                assert!(block.data().iter().all(|&b| b == 0), "an old answer");
                if s.heard == 0 {
                    return block.finished(s.poll_ends);
                }
                s.heard -= 1;
                let answer = s.polls[0];
                if s.polls.len() > 1 {
                    s.polls.pop_front();
                }
                self.named = answer[4..] != STARTING && CODES.iter().any(|c| c.0 == answer[0]);
                block.data()[..8].copy_from_slice(&answer);
                return block.finished(s.poll_ends);
            }
            (0xF5, 1, 0) => {
                assert!(!reads && self.named && self.next.is_none(), "one begin");
                self.next = Some(0);
            }
            (0xF5, 1, 1) => {
                assert!(!reads && self.next == Some(bytes[3].into()), "in order");
                let (.., pieces) = CODES.iter().find(|c| c.0 == s.polls[0][0]).unwrap();
                self.next = Some((usize::from(bytes[3]) + 1) % pieces.len());
            }
            _ => panic!("not a command of this driver: {bytes:02x?}"),
        }
        block.finished(Report::default())
    }
}

/// A picture whose pixels all differ from their neighbours.
fn picture(d: &ThermalrightDiskLcd) -> Frame {
    let (w, h) = (d.info().width, d.info().height);
    let pixel = |i: u32| [(i * 8) as u8, (i / w * 4) as u8, (i / 7 * 8) as u8, 255];
    Frame::from_rgba(w, h, (0..w * h).flat_map(pixel).collect()).unwrap()
}

#[test]
fn a_start_and_a_picture_match_the_golden_packets() {
    let screen = Fake::new(0x33);
    let mut d = screen.driver();
    assert!(screen.blocks().is_empty(), "nothing before the start");
    d.start().unwrap();
    d.show_frame(&picture(&d)).unwrap();
    let golden: Vec<Vec<u8>> = [INQUIRY, POLL, BEGIN, PIECES[0], PIECES[1], PIECES[2]]
        .map(hex)
        .into();
    assert_eq!(screen.blocks(), golden);
    let sent = screen.state().sent.clone();
    assert_eq!(sent[2].data, vec![0; 57_600]);
    // The begin comes 1 s after the poll, the first picture 100 ms after the begin.
    let at: Vec<u128> = sent.iter().map(|s| s.at.as_millis()).collect();
    assert_eq!(at, [0, 0, 1000, 1100, 1100, 1100]);
}

#[test]
fn every_screen_gets_its_size_and_pieces() {
    for (code, size, pieces) in CODES {
        let screen = Fake::new(code);
        let mut d = screen.started();
        assert_eq!((d.info().width, d.info().height), size, "{code:02x}");
        let frame = picture(&d);
        d.show_frame(&frame).unwrap();
        d.show_frame(&frame).unwrap();
        let sent = screen.state().sent.clone();
        assert_eq!(sent.len(), 2 * pieces.len());
        for (i, s) in sent.iter().enumerate() {
            let (index, len) = (i % pieces.len(), pieces[i % pieces.len()]);
            let mut block = vec![0xF5, 1, 1, index as u8, 0, 0, 0, 0, 0, 0, 0, 0];
            block.extend((len as u32).to_le_bytes());
            assert_eq!((&s.block, s.data.len()), (&block, len), "{code:02x}");
        }
        // Together they are the picture.
        let all: Vec<u8> = sent[..pieces.len()]
            .iter()
            .flat_map(|s| s.data.clone())
            .collect();
        assert_eq!(all, d.painter.payload(&frame).unwrap());
        assert_eq!(all.len(), (size.0 * size.1 * 2) as usize);
    }
}

#[test]
fn pixels_are_turned_and_ordered_as_described() {
    for (code, size, _) in CODES {
        let screen = Fake::new(code);
        let mut d = screen.started();
        let frame = picture(&d);
        d.show_frame(&frame).unwrap();
        let data = screen.state().sent[0].data.clone();
        let (w, h) = size;
        // The wide ones go out column by column from the left, each from the bottom up;
        // the squares row by row.
        let places = |i: u32| {
            if w == h {
                (i % w, i / w)
            } else {
                (i / h, h - 1 - i % h)
            }
        };
        for i in 0..1000u32 {
            let (x, y) = places(i);
            let [r, g, b] = frame.pixel(x, y).unwrap().map(u16::from);
            let pixel = ((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3);
            let bytes = if matches!(code, 0x24 | 0x32) {
                pixel.to_le_bytes()
            } else {
                pixel.to_be_bytes()
            };
            assert_eq!(data[i as usize * 2..][..2], bytes, "{code:02x}, pixel {i}");
        }
    }
}

/// Every command there is, also with pieces no picture has.
fn commands() -> Vec<Command> {
    let pictures = [Picture::P240x240, Picture::P320x240, Picture::P320x320];
    let pieces = pictures
        .into_iter()
        .flat_map(|of| (0..=255).map(move |index| Command::Piece { of, index }));
    [Command::Inquiry, Command::Poll, Command::Begin]
        .into_iter()
        .chain(pieces)
        .collect()
}

#[test]
fn nothing_but_the_described_blocks_can_be_made() {
    let mut made: Vec<(Vec<u8>, bool)> = Vec::new();
    for command in commands() {
        // Every length a piece or an answer has, and what lies around them.
        for len in [36, 8_192, 38_400, 57_600, 65_536] {
            for len in [len - 1, len, len + 1, 0, 512, 153_600] {
                if let Ok(block) = Block::new(command, &mut vec![0; len]) {
                    let one = (block.bytes().to_vec(), block.reads());
                    let told = if one.0[0] == 0x12 {
                        usize::from(one.0[4])
                    } else {
                        u32::from_le_bytes(one.0[12..].try_into().unwrap()) as usize
                    };
                    assert_eq!(told, len, "{command:?}");
                    if !made.contains(&one) {
                        made.push(one);
                    }
                }
            }
        }
    }
    let writes = [
        BEGIN,
        PIECES[0],
        PIECES[1],
        PIECES[2],
        // 320×320.
        "F5 01 01 00 00 00 00 00 00 00 00 00 00 00 01 00",
        "F5 01 01 01 00 00 00 00 00 00 00 00 00 00 01 00",
        "F5 01 01 02 00 00 00 00 00 00 00 00 00 00 01 00",
        "F5 01 01 03 00 00 00 00 00 00 00 00 00 20 00 00",
    ];
    let mut described: Vec<(Vec<u8>, bool)> = [INQUIRY, POLL].map(|b| (hex(b), true)).into();
    described.extend(writes.map(|b| (hex(b), false)));
    made.sort();
    described.sort();
    assert_eq!(made, described);
    // So there are two opcodes, none of them one that reads, writes, erases, formats or
    // stops an ordinary disk, and no `F5` of section 11.
    for (block, reads) in made {
        match block[0] {
            0x12 => assert!(reads && block.len() == 6),
            0xF5 => assert!(matches!(
                (&block[1..3], reads),
                ([0, 0], true) | ([1, 0 | 1], false)
            )),
            other => panic!("opcode {other:02x}"),
        }
    }
}

#[test]
fn a_begin_carries_nothing_but_zeros() {
    let mut data = vec![0; BEGIN_LEN];
    assert!(Block::new(Command::Begin, &mut data).is_ok());
    data[BEGIN_LEN - 1] = 1;
    assert!(Block::new(Command::Begin, &mut data).is_err());
}

#[test]
fn only_the_poll_may_end_with_a_reset_and_nothing_with_another_error() {
    let of = Picture::P320x240;
    let report = |status, way, driver, left| Report {
        status,
        way,
        driver,
        left,
    };
    for (command, len) in [
        (Command::Inquiry, INQUIRY_LEN),
        (Command::Poll, POLL_LEN),
        (Command::Begin, BEGIN_LEN),
        (Command::Piece { of, index: 2 }, 38_400),
    ] {
        let mut data = vec![0; len];
        let block = Block::new(command, &mut data).unwrap();
        // Bytes left over say nothing, as far as is known.
        for left in [0, 1, -1, 57_600] {
            assert!(block.finished(report(0, 0, 0, left)).is_ok());
        }
        // The driver status beside a reset isn't known.
        for driver in [0, 8] {
            let judged = block.finished(report(0, RESET, driver, 0));
            assert_eq!(judged.is_ok(), command == Command::Poll, "{command:?}");
        }
        for (status, way, driver) in [
            // Refused by the disk, the device gone, another error of the system's.
            (2, 0, 0),
            (2, RESET, 0),
            (0, 1, 0),
            (0, RESET + 1, 0),
            (0, u32::MAX, 0),
            (0, 0, 8),
        ] {
            let judged = block.finished(report(status, way, driver, 0));
            assert!(
                matches!(judged, Err(DeviceError::Io(_))),
                "{command:?} {status} {way} {driver}"
            );
        }
    }
}

#[test]
fn a_poll_the_system_calls_well_counts_too() {
    let screen = Fake::new(0x65);
    screen.state().poll_ends = Report::default();
    screen.driver().start().unwrap();
    // Any other error ends the attempt, even with a good answer: the device is gone.
    let screen = Fake::new(0x65);
    screen.state().poll_ends.way = 1;
    refused(&screen, "gone");
    assert_eq!(screen.blocks(), [hex(INQUIRY), hex(POLL)]);
}

#[test]
fn an_answer_that_never_came_isnt_taken_from_the_poll_before() {
    let screen = Fake::new(0x33);
    let starting = [0x33, 0, 0, 0, 0xA1, 0xA2, 0xA3, 0xA4];
    screen.state().polls.push_front(starting);
    screen.state().heard = 1;
    let e = refused(&screen, "no second answer");
    assert!(e.to_string().contains("00"), "{e}");
    assert_eq!(screen.blocks(), [INQUIRY, POLL, POLL].map(hex));
}

/// A start that must fail without having written anything, and leave the disk closed.
fn refused(screen: &Fake, why: &str) -> DeviceError {
    let mut d = screen.driver();
    let e = d.start().expect_err(why);
    for sent in &screen.state().sent {
        let reads = sent.block == hex(INQUIRY) || sent.block == hex(POLL);
        assert!(reads, "{why}: {:02x?} went out", sent.block);
    }
    let asked = screen.blocks().len();
    // Nor does anything go out afterwards.
    assert!(d.show_frame(&Frame::solid(320, 240, [9; 3])).is_err());
    d.keepalive().unwrap();
    d.stop().unwrap();
    assert_eq!(screen.blocks().len(), asked, "{why}");
    assert_eq!(screen.opened().1, 0, "{why}: still open");
    e
}

#[test]
fn a_disk_with_another_inquiry_is_refused_before_the_poll() {
    for byte in (0..=255).filter(|b| *b != 1) {
        let screen = Fake::new(0x33);
        screen.state().inquiry[3] = byte;
        let e = refused(&screen, &format!("byte 3 is {byte:02x}"));
        assert!(matches!(e, DeviceError::Unsupported(_)));
        assert_eq!(screen.blocks(), [hex(INQUIRY)]);
    }
}

/// Golden packet 18 has the answers to the poll, section 14 the texts.
#[test]
fn what_owners_screens_say_is_taken() {
    for (vendor, answer, size) in [
        ("USBLCD", "65 82 10 82 00 00 00 00", (320, 320)),
        ("Xsail", "64 82 10 82 00 00 00 00", (320, 320)),
        ("Xsail", "32 00 00 00 F1 F1 F1 86", (320, 240)),
    ] {
        let screen = Fake::new(0);
        {
            let mut s = screen.state();
            s.inquiry[8..].fill(b' ');
            s.inquiry[8..8 + vendor.len()].copy_from_slice(vendor.as_bytes());
            s.inquiry[16..30].copy_from_slice(b"USB PRC System");
            s.polls = VecDeque::from([hex(answer).try_into().unwrap()]);
        }
        let mut d = screen.driver();
        d.start().unwrap();
        assert_eq!((d.info().width, d.info().height), size, "{answer}");
        d.show_frame(&picture(&d)).unwrap();
    }
}

#[test]
fn only_the_five_known_screens_are_written_to() {
    for code in 0..=255 {
        let screen = Fake::new(code);
        if CODES.iter().any(|c| c.0 == code) {
            screen.started();
        } else {
            let e = refused(&screen, &format!("code {code:02x}"));
            assert!(e.to_string().contains(&format!("{code:02x}")), "{e}");
            assert_eq!(screen.blocks(), [hex(INQUIRY), hex(POLL)]);
        }
    }
}

#[test]
fn a_question_that_fails_ends_the_attempt() {
    // An ordinary disk refuses the poll; one that hangs, the inquiry too.
    for good in [0, 1] {
        let screen = Fake::new(0x33);
        screen.state().good = good;
        refused(&screen, "a question failed");
        assert_eq!(screen.blocks().len(), good + 1);
    }
}

#[test]
fn only_one_storage_interface_is_the_screens() {
    assert!(check_interfaces(&[(0x08, 0x06, 0x50)]).is_ok());
    for others in [
        &[][..],
        &[(0x08, 0x06, 0x62)],
        &[(0x08, 0x04, 0x50)],
        &[(0x03, 0x00, 0x00)],
        &[(0x08, 0x06, 0x50), (0x03, 0x00, 0x00)],
        &[(0x08, 0x06, 0x50), (0x08, 0x06, 0x50)],
    ] {
        assert!(check_interfaces(others).is_err(), "{others:02x?}");
    }
}

#[test]
fn a_starting_screen_is_asked_again_every_three_seconds() {
    let starting = [0x33, 0, 0, 0, 0xA1, 0xA2, 0xA3, 0xA4];
    let screen = Fake::new(0x33);
    screen.state().polls.push_front(starting);
    screen.state().polls.push_front(starting);
    screen.driver().start().unwrap();
    let sent = screen.state().sent.clone();
    let blocks = [INQUIRY, POLL, POLL, POLL, BEGIN].map(hex);
    assert_eq!(screen.blocks(), blocks);
    let at: Vec<u64> = sent.iter().map(|s| s.at.as_secs()).collect();
    assert_eq!(at, [0, 0, 3, 6, 7]);
    // One that never ends isn't waited for without a limit.
    let screen = Fake::new(0x33);
    screen.state().polls = VecDeque::from([starting]);
    refused(&screen, "always starting");
    assert_eq!(screen.blocks().len(), 1 + MAX_POLLS as usize);
}

#[test]
fn a_disk_may_take_a_moment_to_appear() {
    let screen = Fake::new(0x33);
    screen.state().missing = 2;
    screen.driver().start().unwrap();
    assert_eq!(screen.state().sent[0].at, 2 * DISK_PAUSE);
    let screen = Fake::new(0x33);
    screen.state().missing = 1000;
    refused(&screen, "no disk");
    assert_eq!(screen.opened(), (0, 0));
    assert!(screen.bus.elapsed() < Duration::from_secs(5));
}

#[test]
fn after_an_error_nothing_goes_out_before_every_check_passed_again() {
    // Whichever command of a picture fails.
    for good in 0..3 {
        let screen = Fake::new(0x33);
        let mut d = screen.started();
        let frame = picture(&d);
        d.show_frame(&frame).unwrap();
        screen.state().sent.clear();
        screen.state().good = good;
        let e = d.show_frame(&frame).unwrap_err();
        assert!(matches!(e, DeviceError::Disconnected), "{e}");
        assert_eq!(screen.opened(), (1, 0), "closed at once");
        assert_eq!(screen.blocks().len(), good + 1, "nothing after the error");
        // Not even when it would go well again.
        screen.state().good = usize::MAX;
        assert!(d.show_frame(&frame).is_err());
        screen.bus.clock().sleep(Duration::from_secs(5));
        d.keepalive().unwrap();
        d.set_option("rotation", &json!("180")).unwrap();
        assert_eq!(screen.blocks().len(), good + 1);
        // The next start is a whole one, on a disk opened anew.
        screen.state().sent.clear();
        d.start().unwrap();
        d.show_frame(&frame).unwrap();
        assert_eq!(screen.opened(), (2, 1));
        assert_eq!(screen.blocks()[..3], [INQUIRY, POLL, BEGIN].map(hex));
    }
}

#[test]
fn a_begin_or_a_still_picture_that_fails_closes_the_disk_too() {
    let screen = Fake::new(0x33);
    screen.state().good = 2;
    assert!(screen.driver().start().is_err());
    assert_eq!((screen.opened(), screen.blocks().len()), ((1, 0), 3));

    let screen = Fake::new(0x33);
    let mut d = screen.started();
    d.show_frame(&picture(&d)).unwrap();
    screen.bus.clock().sleep(STILL_FRAME);
    screen.state().good = 1;
    assert!(matches!(d.keepalive(), Err(DeviceError::Disconnected)));
    assert_eq!(screen.opened(), (1, 0));
}

#[test]
fn a_start_after_sleep_opens_and_checks_the_disk_again() {
    let screen = Fake::new(0x33);
    let mut d = screen.started();
    d.show_frame(&picture(&d)).unwrap();
    screen.state().sent.clear();
    d.start().unwrap();
    assert_eq!(screen.blocks(), [INQUIRY, POLL, BEGIN].map(hex));
    assert_eq!(screen.opened(), (2, 1));
    // Another screen by now: its size counts.
    screen.state().polls = VecDeque::from([[0x64, 0, 0, 0, 0, 0, 0, 0]]);
    d.start().unwrap();
    assert_eq!((d.info().width, d.info().height), (320, 320));
    d.show_frame(&picture(&d)).unwrap();
    // No longer one at all.
    screen.state().polls = VecDeque::from([[0; 8]]);
    screen.state().sent.clear();
    assert!(d.start().is_err());
    assert_eq!(screen.blocks(), [INQUIRY, POLL].map(hex));
    assert_eq!(screen.opened(), (4, 0));
}

#[test]
fn at_the_end_nothing_is_sent() {
    let screen = Fake::new(0x33);
    let mut d = screen.started();
    d.show_frame(&picture(&d)).unwrap();
    screen.state().sent.clear();
    d.stop().unwrap();
    assert_eq!(screen.opened(), (1, 0));
    screen.bus.clock().sleep(Duration::from_secs(5));
    d.keepalive().unwrap();
    assert!(d.show_frame(&picture(&d)).is_err());
    assert!(screen.blocks().is_empty());
}

#[test]
fn pictures_keep_their_pace() {
    let screen = Fake::new(0x33);
    let mut d = screen.started();
    let frame = picture(&d);
    // At most 30 a second, whatever is asked for.
    let before = screen.bus.elapsed();
    for _ in 0..31 {
        d.show_frame(&frame).unwrap();
    }
    assert!(screen.bus.elapsed() - before >= Duration::from_millis(999));
    // A still one goes out again when a second is over, the same as before.
    let last: Vec<Vec<u8>> = {
        let s = screen.state();
        s.sent[s.sent.len() - 3..]
            .iter()
            .map(|s| s.data.clone())
            .collect()
    };
    screen.state().sent.clear();
    d.keepalive().unwrap();
    screen.bus.clock().sleep(Duration::from_millis(500));
    d.keepalive().unwrap();
    assert!(screen.blocks().is_empty());
    screen.bus.clock().sleep(Duration::from_millis(500));
    d.keepalive().unwrap();
    assert_eq!(screen.blocks(), PIECES.map(hex));
    let again: Vec<Vec<u8>> = screen.state().sent.iter().map(|s| s.data.clone()).collect();
    assert_eq!(again, last);
}

#[test]
fn the_user_can_turn_the_picture() {
    let screen = Fake::new(0x33);
    let mut d = screen.driver();
    // Before the start it counts as the one product known.
    assert_eq!((d.info().width, d.info().height), (320, 240));
    d.set_option("rotation", &json!("90")).unwrap();
    assert_eq!((d.info().width, d.info().height), (240, 320));
    d.start().unwrap();
    // Kept, and the pieces stay the screen's.
    assert_eq!((d.info().width, d.info().height), (240, 320));
    d.show_frame(&picture(&d)).unwrap();
    // Half a turn more: the picture goes out again at once.
    screen.state().sent.clear();
    d.set_option("rotation", &json!("270")).unwrap();
    assert_eq!(screen.blocks(), PIECES.map(hex));
    // On its side: the next frame comes in the new size.
    screen.state().sent.clear();
    d.set_option("rotation", &json!("0")).unwrap();
    assert!(screen.blocks().is_empty());
    assert_eq!((d.info().width, d.info().height), (320, 240));
}

#[test]
fn it_offers_live_pictures_and_nothing_else() {
    let screen = Fake::new(0x33);
    let mut d = screen.driver();
    let caps = d.capabilities();
    let live = caps.live.unwrap();
    assert_eq!((live.max_fps, live.default_fps), (30.0, 10.0));
    // What it shows without pictures isn't known, so it isn't offered.
    assert!(!caps.has_device_mode && !caps.can_turn_off && !caps.brightness);
    assert!(caps.flash_images.is_none() && caps.hw_monitor.is_none());
    d.set_mode(&LcdMode::Live).unwrap();
    assert!(d.set_mode(&LcdMode::Device).is_err());
    assert!(d.set_mode(&LcdMode::Off).is_err());
    assert_eq!(d.mode(), Some(LcdMode::Live));
}

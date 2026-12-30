//! Tests for the wireless devices, from the golden packets of `docs/protocols/roccat-air.md`
//! (sections 13 and 16.6).

use super::super::layout::Key;
use super::super::models;
use super::*;
use crate::hid_lamparray::descriptor::parse;
use crate::hid_util::{HidIo, MockIo};
use crate::laptop_usb::tests::descriptor;
use crate::logitech_interface::fixtures::collection;
use crate::read_only::testing::{packet, test_info, written};
use kone::Kone;
use mini::Mini;
use std::sync::{Arc, Mutex};

const RED: Rgb = Rgb::new(255, 0, 0);
const GREEN: Rgb = Rgb::new(0, 255, 0);
const BLUE: Rgb = Rgb::new(0, 0, 255);

/// How the device behind a [`Bench`] takes a message.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mood {
    /// Answers as sections 5 and 16.2 say.
    Awake,
    /// Awake, but its colour frames get no answer (the mouse; section 14).
    Terse,
    /// Asleep, off or out of reach.
    Silent,
    /// Refuses commands.
    Refusing,
    /// Sends answers to other commands only.
    Confused,
    /// The write itself fails.
    Failing,
    Unplugged,
}

/// One of the devices on a [`MockIo`], which also notes when each message came. A clone
/// is another handle to the same device.
#[derive(Clone)]
struct Bench {
    mock: MockIo,
    mood: Arc<Mutex<Mood>>,
    times: Arc<Mutex<Vec<Instant>>>,
}

impl Bench {
    fn new(mood: Mood) -> Self {
        Self {
            mock: MockIo::new(),
            mood: Arc::new(Mutex::new(mood)),
            times: Arc::default(),
        }
    }

    fn turn(&self, mood: Mood) {
        *self.mood.lock().unwrap() = mood;
    }

    /// Notes a message and says how it went; `yes` and `no` are the device's answers.
    fn take(&self, frame: bool, yes: Vec<u8>, no: Vec<u8>) -> DeviceResult<()> {
        self.times.lock().unwrap().push(Instant::now());
        let mood = *self.mood.lock().unwrap();
        match mood {
            Mood::Awake => self.mock.push_reply(yes),
            Mood::Terse if !frame => self.mock.push_reply(yes),
            Mood::Refusing if !frame => self.mock.push_reply(no),
            Mood::Confused if !frame => {
                // The keyboard repeats the command in bytes 2 and 3, the mouse in byte 1.
                for at in if yes[0] == 0x07 { 2..4 } else { 1..2 } {
                    let mut other = yes.clone();
                    other[at] ^= 0x01;
                    self.mock.push_reply(other);
                }
                self.mock.push_reply(yes[..3].to_vec());
            }
            Mood::Terse | Mood::Refusing | Mood::Confused | Mood::Silent => {}
            Mood::Failing => return Err(DeviceError::Io("no".into())),
            Mood::Unplugged => return Err(DeviceError::Disconnected),
        }
        Ok(())
    }

    /// The messages since the last look, in order (`true`: a feature report), and when
    /// each came.
    fn sent(&self) -> Vec<(Instant, bool, Vec<u8>)> {
        let times = std::mem::take(&mut *self.times.lock().unwrap());
        let sent = self.mock.sequence();
        self.mock.clear();
        assert_eq!(times.len(), sent.len());
        times
            .into_iter()
            .zip(sent)
            .map(|(t, (feature, m))| (t, feature, m))
            .collect()
    }

    /// The same without the times.
    fn messages(&self) -> Vec<(bool, Vec<u8>)> {
        self.sent().into_iter().map(|(_, f, m)| (f, m)).collect()
    }
}

impl HidIo for Bench {
    /// The mouse's messages, and the keyboard's colours, which are never answered.
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.mock.write(data)?;
        let mut yes = packet("10 00 02 00 00 AC", LEN);
        yes[1] = data[2];
        let mut no = packet("10 00 02 00 00 00 05", LEN);
        no[1] = data[2];
        if data[1] == 0x07 {
            // Something else it reports, which is no answer to anything.
            (yes, no) = (packet("07 05 33 09", LEN), packet("07 05 33 09", LEN));
        }
        self.take(data[1] == 0x07 || data[2] == 0x10, yes, no)?;
        Ok(data.len())
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.mock.read_timeout(buf, timeout_ms)
    }

    /// The keyboard's commands.
    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.mock.send_feature_report(data)?;
        let mut yes = packet("07 03 00 00 01", LEN);
        yes[2..4].copy_from_slice(&data[2..4]);
        let mut no = yes.clone();
        no[4] = 0xE0;
        self.take(false, yes, no)
    }

    fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
        panic!("nothing is ever read this way")
    }
}

/// Nobody on a cable: a flag of one's own, as tests run side by side.
fn nobody() -> &'static AtomicBool {
    Box::leak(Box::new(AtomicBool::new(false)))
}

/// A device with a clock that only the test moves, for the pause between two tries.
struct Rig<T: Talk> {
    d: Air<T>,
    bench: Bench,
    now: Arc<Mutex<Instant>>,
}

impl<T: Talk> Rig<T> {
    fn new(
        talk: impl Fn(Bench) -> T,
        mood: Mood,
        by_air: bool,
        cabled: &'static AtomicBool,
    ) -> Self {
        let bench = Bench::new(mood);
        let mut d = Air::new(talk(bench.clone()), test_info(DRIVER), by_air, cabled);
        let now = Arc::new(Mutex::new(Instant::now()));
        d.clock = Clock(Some(now.clone()));
        Self { d, bench, now }
    }

    fn later(&self, by: Duration) {
        *self.now.lock().unwrap() += by;
    }
}

fn keyboard(b: Bench) -> Mini<Bench> {
    Mini::new(b.clone(), b)
}

/// By air, alone.
fn mini(mood: Mood) -> Rig<Mini<Bench>> {
    Rig::new(keyboard, mood, true, nobody())
}

fn kone(mood: Mood) -> Rig<Kone<Bench>> {
    Rig::new(Kone::new, mood, true, nobody())
}

/// A command of the keyboard, and a report of its colours.
fn command(hex: &str) -> (bool, Vec<u8>) {
    (true, packet(hex, LEN))
}

fn output(hex: &str) -> (bool, Vec<u8>) {
    (false, written(hex, LEN))
}

/// The five parts of a frame with nothing lit.
fn dark_frame() -> Vec<(bool, Vec<u8>)> {
    (0..5)
        .map(|p| output(&format!("07 31 33 01 {p:02X}")))
        .collect()
}

const THERE: &str = "10 0A 01 00 00";
const GONE: &str = "10 0A 01 00 01";
/// The mouse's golden packet 1: first LED red, second blue.
const RED_BLUE: &str = "10 10 0B 00 09 64 64 64 06 FF 00 00 00 00 FF";

// ---------------------------------------------------------------------------
// The Vulcan II Mini Air

/// Golden packets 1, 2 and 4 with the order of section 7: two commands, a black frame
/// for each layer, "active", the frame; "gone" at the end and nothing else.
#[test]
fn the_keyboard_starts_shows_a_frame_and_stops_as_described() {
    let mut r = mini(Mood::Awake);
    assert!(r.bench.messages().is_empty(), "nothing before Start");
    r.d.start().unwrap();
    let mut start = vec![command("07 03 33 01"), command("07 03 33 02")];
    start.extend(dark_frame());
    start.extend([output("07 31 33 02 00"), output("07 31 33 02 01")]);
    start.push(command("07 04 88 00 01"));
    assert_eq!(r.bench.messages(), start);

    let mut leds = vec![Rgb::BLACK; r.d.total_leds()];
    leds[0] = RED;
    r.d.write_frame(&leds).unwrap();
    let mut esc = dark_frame();
    esc[0] = output("07 31 33 01 00 FF 00 00");
    assert_eq!(r.bench.messages(), esc);

    r.d.stop().unwrap();
    assert_eq!(r.bench.messages(), vec![command("07 04 88 00 00")]);
    // Nothing twice, and nothing once it is stopped.
    r.d.stop().unwrap();
    r.d.write_frame(&leds).unwrap();
    r.d.keepalive().unwrap();
    assert!(r.bench.messages().is_empty());
}

/// Golden packet 3, whose blue is what goes over the wire: a blue key is sent dimmed.
#[test]
fn the_last_part_carries_the_space_bar() {
    let mut raw = [Rgb::BLACK; 15];
    raw[66 - 4 * 15] = BLUE;
    let zeros = "00 ".repeat(20);
    let golden = |blue: &str| written(&format!("07 31 33 01 04 {zeros}{blue}"), LEN);
    assert_eq!(mini::part(1, 4, &raw).to_vec(), golden("FF"));

    let mut r = mini(Mood::Awake);
    r.d.start().unwrap();
    r.bench.messages();
    let names = &r.d.zones()[0].led_names;
    let space = names.iter().position(|n| n == "Space").unwrap();
    let mut leds = vec![Rgb::BLACK; r.d.total_leds()];
    leds[space] = BLUE;
    r.d.write_frame(&leds).unwrap();
    assert_eq!(r.bench.messages()[4], (false, golden("40")));
}

#[test]
fn white_goes_out_as_section_9_balances_it() {
    for (c, sent) in [
        (Rgb::WHITE, Rgb::new(0xFF, 0x59, 0x40)),
        (RED, RED),
        (GREEN, Rgb::new(0, 0x59, 0)),
        (BLUE, Rgb::new(0, 0, 0x40)),
        (Rgb::new(100, 100, 100), Rgb::new(100, 35, 25)),
        (Rgb::BLACK, Rgb::BLACK),
    ] {
        assert_eq!(mini::balanced(c), sent);
    }
    // On every key of the keyboard, and nowhere else.
    let mut r = mini(Mood::Awake);
    r.d.start().unwrap();
    r.bench.messages();
    r.d.write_frame(&vec![Rgb::WHITE; r.d.total_leds()])
        .unwrap();
    let sent = r.bench.messages();
    let dark: Vec<usize> = (0..75)
        .filter(|led| {
            let at = 6 + 3 * (led % 15);
            let got = &sent[led / 15].1[at..at + 3];
            assert!(
                got == [0xFF, 0x59, 0x40] || got == [0; 3],
                "LED {led}: {got:02X?}"
            );
            got == [0; 3]
        })
        .collect();
    // The ANSI backslash and the keys only a Japanese board has.
    assert_eq!(dark, [28, 63, 64, 65, 67, 68]);
}

/// Section 7: 50 ms after each live-colours command. Section 8: 10 ms after each part, so
/// at most 20 frames a second.
#[test]
fn the_keyboards_pauses() {
    let mut r = mini(Mood::Awake);
    assert_eq!(r.d.capabilities().output.max_fps(), Some(20.0));
    r.d.start().unwrap();
    for c in [RED, GREEN, BLUE] {
        r.d.write_frame(&vec![c; r.d.total_leds()]).unwrap();
    }
    let sent = r.bench.sent();
    assert_eq!(sent.len(), 10 + 3 * 5);
    for (i, pair) in sent.windows(2).enumerate() {
        let least = match i {
            0 | 1 => 50,
            // "Active", answered at once.
            9 => 0,
            _ => 10,
        };
        let gap = pair[1].0 - pair[0].0;
        assert!(
            gap >= Duration::from_millis(least),
            "after message {i}: {gap:?}"
        );
    }
    for (a, b) in [(10, 15), (15, 20)] {
        assert!(sent[b].0 - sent[a].0 >= Duration::from_millis(50));
    }
}

#[test]
fn the_keyboards_led_numbers_follow_section_9() {
    let iso = mini::keys(mini::LAYOUTS[0].1);
    let ansi = mini::keys(mini::LAYOUTS[1].1);
    assert_eq!((iso.len(), ansi.len()), (69, 68));
    let led = |keys: &[Key], name: &str| keys.iter().find(|k| k.name == name).map(|k| k.led);
    for keys in [&iso, &ansi] {
        for (name, n) in [
            ("Esc", 0),
            ("1", 1),
            ("0", 10),
            ("-", 11),
            ("=", 12),
            ("Backspace", 13),
            ("Del", 14),
            ("Tab", 15),
            ("Q", 16),
            ("P", 25),
            ("[", 26),
            ("]", 27),
            ("Home", 29),
            ("Caps Lock", 30),
            ("A", 31),
            ("L", 39),
            (";", 40),
            ("'", 41),
            ("Enter", 43),
            ("PgUp", 44),
            ("Left Shift", 45),
            ("Z", 47),
            ("M", 53),
            (",", 54),
            (".", 55),
            ("/", 56),
            ("Right Shift", 57),
            ("Up", 58),
            ("PgDn", 59),
            ("Left Ctrl", 60),
            ("Left Win", 61),
            ("Left Alt", 62),
            ("Space", 66),
            ("Right Alt", 69),
            ("Fn", 70),
            ("Right Ctrl", 71),
            ("Left", 72),
            ("Down", 73),
            ("Right", 74),
        ] {
            assert_eq!(led(keys, name), Some(n), "{name}");
        }
    }
    // What only one of the two has.
    for (name, on_iso, on_ansi) in [
        ("\\", None, Some(28)),
        ("#", Some(42), None),
        ("\\ (ISO)", Some(46), None),
    ] {
        assert_eq!(
            (led(&iso, name), led(&ansi, name)),
            (on_iso, on_ansi),
            "{name}"
        );
    }
}

#[test]
fn the_user_chooses_the_keyboards_layout() {
    let mut r = mini(Mood::Awake);
    r.d.start().unwrap();
    let options = r.d.options();
    let candela_core::OptionKind::Choice { options: choices } = &options[0].kind else {
        panic!("a choice")
    };
    assert_eq!(
        (options.len(), choices),
        (1, &vec!["ISO".to_string(), "ANSI".to_string()])
    );
    assert_eq!(r.d.total_leds(), 69);
    r.d.set_option("key_layout", &serde_json::json!("ANSI"))
        .unwrap();
    assert_eq!(r.d.total_leds(), 68);
    assert_eq!(r.d.options()[0].value, serde_json::json!("ANSI"));
    assert!(r.d.zones()[0].led_names.contains(&"\\".to_string()));
    assert!(
        r.d.set_option("key_layout", &serde_json::json!("JIS"))
            .is_err()
    );
    assert!(r.d.set_option("brightness", &serde_json::json!(1)).is_err());
    // The next frame goes out whole, for the new keys.
    r.bench.messages();
    r.d.write_frame(&[Rgb::BLACK; 68]).unwrap();
    assert_eq!(r.bench.messages(), dark_frame());
}

/// Section 11: of all commands only the four, to the letter, and only where they belong.
#[test]
fn nothing_else_goes_to_the_keyboards_command_collection() {
    use mini::{Out, allowed};
    let own = [
        "07 03 33 01",
        "07 03 33 02",
        "07 04 88 00 01",
        "07 04 88 00 00",
    ]
    .map(|h| packet(h, LEN));
    for m in &own {
        assert!(allowed(Out::Command(m)).is_ok());
        // Not as colours, with or without the 00 in front, nor in another length.
        assert!(allowed(Out::Colours(m)).is_err());
        assert!(allowed(Out::Colours(&[&[0], &m[..]].concat())).is_err());
        assert!(allowed(Out::Command(&m[..63])).is_err());
        assert!(allowed(Out::Command(&[&m[..], &[0]].concat())).is_err());
        for at in 0..LEN {
            for v in 0..=255u8 {
                let mut other = m.clone();
                other[at] = v;
                assert_eq!(
                    allowed(Out::Command(&other)).is_ok(),
                    own.contains(&other),
                    "{other:02X?}"
                );
            }
        }
    }
    // The table of section 11, then every command there could be.
    for (bad, what) in [
        ("07 09 33 03 00 00 64 FF 00 00", "a built-in effect"),
        ("07 09 34 01", "custom colours"),
        ("07 05 24 00 64", "a profile's brightness"),
        ("07 04 51 00 01", "the profile"),
        ("07 09 53 01", "settings"),
        ("07 09 5A 01", "settings"),
        ("07 09 15 01", "keys and macros"),
        ("07 03 50 01", "the factory reset"),
        ("07 09 54 01", "sleep times"),
        ("07 09 74 01", "power"),
    ] {
        let m = packet(bad, LEN);
        assert!(allowed(Out::Command(&m)).is_err(), "{what}");
        assert!(allowed(Out::Colours(&written(bad, LEN))).is_err(), "{what}");
    }
    for b in 0..=u16::MAX {
        let [c, sub] = b.to_be_bytes();
        for (len, data) in [(3, 0), (4, 0), (4, 1), (9, 1)] {
            let mut m = packet("07", LEN);
            m[1..5].copy_from_slice(&[len, c, sub, data]);
            assert_eq!(
                allowed(Out::Command(&m)).is_ok(),
                own.contains(&m),
                "{:02X?}",
                &m[..5]
            );
        }
    }
}

/// The colour collection takes the parts of the two layers, any colours in them, and
/// nothing else.
#[test]
fn nothing_else_goes_to_the_keyboards_colour_collection() {
    use mini::{Out, allowed};
    for (layer, parts) in [(1u8, 5u8), (2, 2)] {
        for number in 0..parts {
            let m = mini::part(layer, number.into(), &[Rgb::WHITE; 15]);
            assert!(allowed(Out::Colours(&m)).is_ok());
            assert!(allowed(Out::Command(&m)).is_err());
            assert!(allowed(Out::Command(&m[1..])).is_err());
            assert!(allowed(Out::Colours(&m[..64])).is_err());
            assert!(allowed(Out::Colours(&m[1..])).is_err());
            assert!(allowed(Out::Colours(&[&m[..], &[0]].concat())).is_err());
            // The first five bytes to the letter, the 15 colours free, the rest 00.
            for at in 0..m.len() {
                let mut other = m;
                other[at] ^= 0x55;
                assert_eq!(
                    allowed(Out::Colours(&other)).is_ok(),
                    (6..51).contains(&at),
                    "byte {at}"
                );
            }
        }
    }
    for layer in 0..=255u8 {
        for number in 0..=255u8 {
            let mut m = mini::part(1, 0, &[]);
            m[4..6].copy_from_slice(&[layer, number]);
            let own = (layer == 1 && number < 5) || (layer == 2 && number < 2);
            assert_eq!(
                allowed(Out::Colours(&m)).is_ok(),
                own,
                "layer {layer}, part {number}"
            );
        }
    }
    assert!(allowed(Out::Colours(&[])).is_err() && allowed(Out::Command(&[])).is_err());
}

/// A refusal ends the tries at once, silence after five; then nothing for five seconds,
/// and one message at a time, each after twice the pause, until it is answered.
#[test]
fn a_keyboard_that_isnt_there_gets_one_message_every_few_seconds() {
    for (mood, first) in [(Mood::Refusing, 1), (Mood::Silent, 5), (Mood::Failing, 1)] {
        let mut r = mini(mood);
        r.d.start().unwrap();
        assert_eq!(
            r.bench.messages(),
            vec![command("07 03 33 01"); first],
            "{mood:?}"
        );
        let leds = vec![RED; r.d.total_leds()];
        for _ in 0..5 {
            r.d.write_frame(&leds).unwrap();
            r.d.keepalive().unwrap();
        }
        r.later(TRY_AGAIN - Duration::from_millis(1));
        r.d.write_frame(&leds).unwrap();
        assert!(r.bench.messages().is_empty(), "{mood:?}: too early");
        let mut pause = TRY_AGAIN;
        for _ in 0..3 {
            r.later(pause);
            r.d.keepalive().unwrap();
            r.d.write_frame(&leds).unwrap();
            assert_eq!(r.bench.messages(), vec![command("07 03 33 01")], "{mood:?}");
            pause *= 2;
        }
        // It wakes up: Start, and the colours it missed.
        r.bench.turn(Mood::Awake);
        r.later(pause);
        r.d.keepalive().unwrap();
        let sent = r.bench.messages();
        assert_eq!(sent.len(), 10 + 5, "{mood:?}");
        assert_eq!(
            sent[10].1[..9],
            written("07 31 33 01 00 FF 00 00", LEN)[..9]
        );
        // The service can tell nothing of all this from errors or a warning.
        assert_eq!(r.d.warning(), None);
    }
}

/// Silence is only taken for sleep from one that has answered; the others get fewer and
/// fewer messages, down to one a minute.
#[test]
fn one_that_never_answered_is_tried_less_and_less_often() {
    let mut r = mini(Mood::Silent);
    let due = |r: &mut Rig<Mini<Bench>>, seconds: u64| {
        r.later(Duration::from_secs(seconds) - Duration::from_millis(1));
        r.d.keepalive().unwrap();
        assert!(r.bench.messages().is_empty(), "{seconds} s: too early");
        r.later(Duration::from_millis(1));
        r.d.keepalive().unwrap();
        r.bench.messages().len()
    };
    r.d.start().unwrap();
    assert_eq!(r.bench.messages().len(), TRIES);
    for seconds in [5, 10, 20, 40, 60, 60] {
        assert_eq!(due(&mut r, seconds), 1, "{seconds} s");
    }
    // Reconnect, or the PC woke up: from the start.
    r.d.start().unwrap();
    assert_eq!(r.bench.messages().len(), TRIES);
    assert_eq!(due(&mut r, 5), 1);
    assert_eq!(due(&mut r, 10), 1);
    // It answers; when it goes, every five seconds.
    r.bench.turn(Mood::Awake);
    assert!(due(&mut r, 20) > 1);
    r.bench.turn(Mood::Failing);
    r.d.write_frame(&vec![RED; r.d.total_leds()]).unwrap();
    r.bench.messages();
    for _ in 0..4 {
        assert_eq!(due(&mut r, 5), 1);
    }
}

// ---------------------------------------------------------------------------
// The Kone Pro Air

/// Section 16.6, and the order of 16.4.
#[test]
fn the_mouse_starts_shows_a_frame_and_stops_as_described() {
    let mut r = kone(Mood::Awake);
    assert!(r.bench.messages().is_empty(), "nothing before Start");
    r.d.start().unwrap();
    r.d.write_frame(&[RED, BLUE]).unwrap();
    r.d.stop().unwrap();
    assert_eq!(r.bench.messages(), [THERE, RED_BLUE, GONE].map(output));
    // Nothing twice, and nothing once it is stopped.
    r.d.stop().unwrap();
    r.d.write_frame(&[RED, RED]).unwrap();
    r.d.keepalive().unwrap();
    assert!(r.bench.messages().is_empty());
}

/// "At least 30 ms apart, and only when a colour changed": the first holds for all of its
/// messages, also those that get no answer.
#[test]
fn the_mouses_messages_are_30_ms_apart() {
    let mut r = kone(Mood::Awake);
    assert_eq!(r.d.capabilities().output.max_fps(), Some(30.0));
    r.d.start().unwrap();
    for colours in [
        [RED, RED],
        [RED, RED],
        [RED, BLUE],
        [RED, BLUE],
        [GREEN, BLUE],
    ] {
        r.d.write_frame(&colours).unwrap();
    }
    r.bench.turn(Mood::Silent);
    r.d.stop().unwrap();
    let sent = r.bench.sent();
    assert_eq!(sent.len(), 1 + 3 + 5);
    for pair in sent.windows(2) {
        assert!(
            pair[1].0 - pair[0].0 >= Duration::from_millis(30),
            "{pair:?}"
        );
    }
    // The service asks for a still picture again now and then.
    let mut r = kone(Mood::Awake);
    r.d.start().unwrap();
    r.d.write_frame(&[RED, BLUE]).unwrap();
    r.d.forget_shown();
    r.d.write_frame(&[RED, BLUE]).unwrap();
    assert_eq!(r.bench.messages(), [THERE, RED_BLUE, RED_BLUE].map(output));
}

/// Section 16.5: only the three messages, with any colours in the frame.
#[test]
fn nothing_else_goes_to_the_mouse() {
    use kone::allowed;
    let frame = written(RED_BLUE, LEN);
    let own = [THERE, GONE].map(|h| written(h, LEN));
    assert!(allowed(&frame).is_ok() && own.iter().all(|m| allowed(m).is_ok()));
    // Every command there is, written or read, with the data of the three.
    for direction in 0..=255u8 {
        for command in 0..=255u8 {
            for good in own.iter().chain([&frame]) {
                let mut m = good.clone();
                m[1..3].copy_from_slice(&[direction, command]);
                assert_eq!(allowed(&m).is_ok(), m == *good, "{:02X?}", &m[..6]);
            }
        }
    }
    // The commands of the table by themselves.
    for command in [
        0x11, 0x50, 0x71, 0x72, 0x03, 0x13, 0x06, 0x60, 0x61, 0x01, 0x02, 0x04, 0x05, 0x09, 0x70,
    ] {
        for direction in [0x10, 0x90] {
            for data in [
                &[][..],
                &[0x01, 0x00, 0x00],
                &[0x01, 0x00, 0x01],
                &[0x0B, 0x00, 0x09, 0x64, 0x64, 0x64, 0x06],
            ] {
                let mut m = vec![0; LEN + 1];
                m[1..3].copy_from_slice(&[direction, command]);
                m[3..3 + data.len()].copy_from_slice(data);
                assert!(allowed(&m).is_err(), "{direction:02X} {command:02X}");
            }
        }
    }
    for good in own.iter().chain([&frame]) {
        for at in 0..good.len() {
            for v in 0..=255u8 {
                let mut m = good.clone();
                m[at] = v;
                let ok =
                    own.contains(&m) || m == *good || (*good == frame && (10..16).contains(&at));
                assert_eq!(allowed(&m).is_ok(), ok, "byte {at}: {v:02X}");
            }
        }
        for len in (0..LEN + 1).chain([LEN + 2, 2 * LEN]) {
            let mut m = good.clone();
            m.resize(len, 0);
            assert!(allowed(&m).is_err(), "{len} bytes");
        }
    }
}

#[test]
fn a_mouse_that_isnt_there_gets_one_message_every_few_seconds() {
    for (mood, first) in [(Mood::Refusing, 1), (Mood::Silent, 5), (Mood::Failing, 1)] {
        let mut r = kone(mood);
        r.d.start().unwrap();
        assert_eq!(r.bench.messages(), vec![output(THERE); first], "{mood:?}");
        r.d.write_frame(&[RED, BLUE]).unwrap();
        r.later(TRY_AGAIN - Duration::from_millis(1));
        r.d.keepalive().unwrap();
        assert!(r.bench.messages().is_empty(), "{mood:?}: too early");
        r.later(Duration::from_millis(1));
        r.d.keepalive().unwrap();
        r.d.keepalive().unwrap();
        assert_eq!(r.bench.messages(), vec![output(THERE)], "{mood:?}");
        r.bench.turn(Mood::Awake);
        r.later(2 * TRY_AGAIN);
        r.d.keepalive().unwrap();
        assert_eq!(
            r.bench.messages(),
            [THERE, RED_BLUE].map(output),
            "{mood:?}"
        );
    }
}

/// A mouse that answered its frames and no longer does sleeps: Start again when it wakes.
#[test]
fn a_mouse_that_falls_asleep_gets_no_more_frames() {
    let mut r = kone(Mood::Awake);
    r.d.start().unwrap();
    r.d.write_frame(&[RED, RED]).unwrap();
    r.d.write_frame(&[RED, BLUE]).unwrap();
    r.bench.turn(Mood::Silent);
    // A lost answer or two are nothing yet.
    for c in [GREEN, RED, GREEN] {
        r.d.write_frame(&[c, c]).unwrap();
    }
    assert_eq!(r.bench.messages().len(), 1 + 2 + 3);
    std::thread::sleep(Duration::from_millis(1000));
    r.d.write_frame(&[RED, BLUE]).unwrap();
    r.d.write_frame(&[RED, RED]).unwrap();
    r.d.write_frame(&[RED, BLUE]).unwrap();
    assert!(r.bench.messages().is_empty());
    r.bench.turn(Mood::Awake);
    r.later(TRY_AGAIN);
    r.d.keepalive().unwrap();
    assert_eq!(r.bench.messages(), [THERE, RED_BLUE].map(output));
}

/// Whether frames are answered isn't known: silence says nothing before one was.
#[test]
fn a_mouse_that_never_answers_frames_keeps_getting_them() {
    let mut r = kone(Mood::Terse);
    r.d.start().unwrap();
    r.d.write_frame(&[RED, RED]).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    for c in [GREEN, RED, GREEN] {
        r.d.write_frame(&[c, c]).unwrap();
    }
    assert_eq!(r.bench.messages().len(), 1 + 4);
}

// ---------------------------------------------------------------------------
// Both

/// By air a failed or lost message only says that nobody is there, or the service would
/// open the receiver again and again; on the cable it is an error like any other. A
/// receiver that was pulled out is gone either way.
#[test]
fn on_the_cable_silence_is_an_error() {
    for (mood, by_air, fails) in [
        (Mood::Silent, true, false),
        (Mood::Refusing, true, false),
        (Mood::Failing, true, false),
        (Mood::Unplugged, true, true),
        (Mood::Silent, false, true),
        (Mood::Refusing, false, true),
        (Mood::Failing, false, true),
        (Mood::Unplugged, false, true),
    ] {
        let what = format!("{mood:?}, by air: {by_air}");
        let mut m = Rig::new(keyboard, mood, by_air, nobody());
        let mut k = Rig::new(Kone::new, mood, by_air, nobody());
        for (start, stop, sent) in [
            (m.d.start(), m.d.stop(), m.bench.messages()),
            (k.d.start(), k.d.stop(), k.bench.messages()),
        ] {
            assert_eq!(start.is_err(), fails, "{what}: {start:?}");
            if let Err(e) = start {
                assert_eq!(
                    matches!(e, DeviceError::Disconnected),
                    mood == Mood::Unplugged,
                    "{what}"
                );
            }
            assert_eq!(
                stop.is_err(),
                fails && matches!(mood, Mood::Failing | Mood::Unplugged),
                "{what}: {stop:?}"
            );
            // It may have taken what it didn't answer: "gone" goes out all the same.
            let last = &sent.last().unwrap().1;
            assert!(
                [packet("07 04 88 00 00", LEN), written(GONE, LEN)].contains(last),
                "{what}: {last:02X?}"
            );
        }
    }
    // The same while it runs.
    for by_air in [true, false] {
        let mut m = Rig::new(keyboard, Mood::Awake, by_air, nobody());
        m.d.start().unwrap();
        m.bench.turn(Mood::Failing);
        assert_eq!(
            m.d.write_frame(&vec![RED; m.d.total_leds()]).is_ok(),
            by_air
        );
        m.bench.turn(Mood::Unplugged);
        m.later(TRY_AGAIN);
        let gone = m.d.write_frame(&vec![RED; m.d.total_leds()]);
        assert!(matches!(gone, Err(DeviceError::Disconnected)), "{gone:?}");
    }
}

/// Answers to other commands, half an answer and one from before the question don't count.
#[test]
fn an_answer_has_to_repeat_its_command() {
    let (mut m, mut k) = (mini(Mood::Confused), kone(Mood::Confused));
    m.bench.mock.push_reply(packet("07 03 33 01 01", LEN));
    k.bench.mock.push_reply(packet("10 0A 02 00 00 AC", LEN));
    m.d.start().unwrap();
    k.d.start().unwrap();
    assert_eq!(m.bench.messages(), vec![command("07 03 33 01"); 5]);
    assert_eq!(k.bench.messages(), vec![output(THERE); 5]);
}

/// Section 16.1: with both there, the cable. A device that doesn't work on its cable
/// doesn't keep its receiver dark.
#[test]
fn a_receiver_rests_while_its_device_is_lit_on_the_cable() {
    let cabled = nobody();
    let mut air = Rig::new(Kone::new, Mood::Awake, true, cabled);
    let mut cable = Rig::new(Kone::new, Mood::Silent, false, cabled);
    air.d.start().unwrap();
    air.d.write_frame(&[RED, BLUE]).unwrap();
    assert!(cable.d.start().is_err());
    cable.d.stop().unwrap();
    air.d.write_frame(&[RED, RED]).unwrap();
    assert_eq!(air.bench.messages().len(), 3);

    cable.bench.turn(Mood::Awake);
    cable.d.start().unwrap();
    for c in [RED, GREEN, BLUE] {
        air.d.write_frame(&[c, c]).unwrap();
        air.later(TRY_AGAIN);
    }
    air.d.write_frame(&[RED, BLUE]).unwrap();
    air.d.keepalive().unwrap();
    assert!(air.bench.messages().is_empty());

    // Off the cable: Start by air, with the latest colours.
    drop(cable.d);
    air.d.keepalive().unwrap();
    assert_eq!(air.bench.messages(), [THERE, RED_BLUE].map(output));

    // Stopped while it hangs on the cable: nothing goes out by air either.
    let mut cable = Rig::new(Kone::new, Mood::Awake, false, cabled);
    cable.d.start().unwrap();
    air.d.stop().unwrap();
    assert!(air.bench.messages().is_empty());
    cable.d.stop().unwrap();
    assert!(!cabled.load(Ordering::Relaxed));
}

/// A device that took Start once and sleeps now gets "gone" once at Stop.
#[test]
fn stop_tries_once_when_nobody_is_there() {
    let mut r = kone(Mood::Awake);
    r.d.start().unwrap();
    r.d.write_frame(&[RED, BLUE]).unwrap();
    r.bench.turn(Mood::Failing);
    r.d.write_frame(&[RED, RED]).unwrap();
    r.bench.turn(Mood::Silent);
    r.bench.messages();
    r.d.stop().unwrap();
    assert_eq!(r.bench.messages(), vec![output(GONE)]);
    // Never started: nothing to end.
    let mut r = mini(Mood::Awake);
    r.d.stop().unwrap();
    assert!(r.bench.messages().is_empty());
}

#[test]
fn frames_need_one_colour_for_each_led() {
    let mut r = kone(Mood::Awake);
    r.d.start().unwrap();
    r.bench.messages();
    for n in [0, 1, 3] {
        assert!(r.d.write_frame(&vec![RED; n]).is_err());
    }
    assert!(r.bench.messages().is_empty());
}

#[test]
fn a_still_picture_goes_out_again_less_often_by_air() {
    for (by_air, rule) in [(true, Resend::SLOW), (false, Resend::DEFAULT)] {
        assert_eq!(
            Rig::new(keyboard, Mood::Awake, by_air, nobody()).d.resend(),
            rule
        );
        assert_eq!(
            Rig::new(Kone::new, Mood::Awake, by_air, nobody())
                .d
                .resend(),
            rule
        );
    }
}

/// Section 3 and 16.2: what the collections have to take and give before anything is sent.
#[test]
fn the_reports_have_to_be_the_ones_described() {
    let both = |input, output| {
        [
            descriptor(Kind::Input, None, input),
            descriptor(Kind::Output, None, output),
        ]
        .concat()
    };
    assert!(check_reports(&both(64, 64)).is_ok());
    assert!(check_reports(&both(64, 63)).is_err());
    assert!(check_reports(&both(32, 64)).is_err());
    assert!(check_reports(&descriptor(Kind::Output, None, 64)).is_err());
    assert!(check_reports(&[]).is_err());
    let numbered = [
        descriptor(Kind::Input, Some(7), 64),
        descriptor(Kind::Output, Some(7), 64),
    ]
    .concat();
    assert!(check_reports(&numbered).is_err());

    // The keyboard's commands: feature report 07 with 63 bytes after it, on page FF00.
    let takes = |desc: &[u8]| mini::takes_commands(&parse(desc).unwrap());
    let on_page = |page: u16, id, len| {
        let mut desc = descriptor(Kind::Feature, Some(id), len);
        desc[1..3].copy_from_slice(&page.to_le_bytes());
        desc
    };
    assert!(takes(&on_page(0xFF00, 7, 63)));
    assert!(!takes(&on_page(0xFF00, 7, 64)));
    assert!(!takes(&on_page(0xFF00, 6, 63)));
    assert!(!takes(&on_page(0xFF01, 7, 63)));
    assert!(
        !takes(&collection(0xFF00, 1, &[(7, 63, 63)])),
        "not a feature report"
    );
    // Beside the interface's other collections.
    assert!(takes(
        &[collection(0x000C, 1, &[(3, 2, 0)]), on_page(0xFF00, 7, 63)].concat()
    ));
}

#[test]
fn the_four_ids_and_where_they_take_their_colours() {
    let listed = ENTRIES.map(|e| (e.vid, e.pid, e.interface, e.usage_page, e.usage));
    let page = |pid, interface, page| (0x1E7D, Some(pid), Some(interface), Some(page), Some(1));
    assert_eq!(
        listed,
        [
            page(0x6978, 1, 0x00FF),
            page(0x3AA9, 1, 0x00FF),
            page(0x2C92, 1, 0xFF13),
            page(0x2C8E, 2, 0xFF00)
        ]
    );
    assert!(ENTRIES.iter().all(|e| e.experimental && e.driver == DRIVER));
    for pid in 0..=u16::MAX {
        let ours = [0x6978, 0x3AA9, 0x2C92, 0x2C8E].contains(&pid);
        assert_eq!(find(0x1E7D, pid).is_some(), ours, "{pid:04x}");
        assert!(find(0x10F5, pid).is_none());
        if ours {
            assert_eq!(models::never_open(0x1E7D, pid), None);
        }
    }
    // While their firmware is written.
    for pid in [0x697B, 0x6979, 0x2C8C, 0x2C8F] {
        assert!(models::never_open(0x1E7D, pid).is_some(), "{pid:04x}");
    }
}

#[test]
fn they_describe_themselves_shortly() {
    let (m, k) = (mini(Mood::Awake), kone(Mood::Awake));
    for notes in [m.d.capabilities().notes, k.d.capabilities().notes] {
        assert!(
            notes[0].starts_with("Untested. Candela saves nothing on the"),
            "{notes:?}"
        );
        assert!(notes.iter().all(|n| n.len() < 100), "{notes:?}");
    }
    assert_eq!(k.d.zones()[0].led_names, ["LED 1", "LED 2"]);
    let sleep = m.d.sleep_lighting();
    assert!(!sleep.off_and_dim && sleep.effects.is_empty() && sleep.note.is_some());
}

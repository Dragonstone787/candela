//! The receivers against section 13's golden packets, and the rules that keep their
//! fans safe.

use super::*;
use crate::hid_util::MockIo;
use crate::lianli_wireless::{Mac, Reach};
use std::sync::{Arc, Mutex};

/// A message or reply: `head`, then zeros.
fn msg(head: &[u8]) -> Vec<u8> {
    let mut m = head.to_vec();
    m.resize(LEN, 0);
    m
}

const ADDRESS: Mac = [1, 2, 3, 4, 5, 6];

/// Section 13's status, spelled out: three TL FLEX fans at 1000 rpm and duty 128, the
/// receiver on the left, not bound.
fn golden_status() -> Vec<u8> {
    let mut m = vec![0x12, 1, 2, 3, 4, 5, 6];
    m.extend([0; 13]);
    m.push(3);
    m.extend([0; 4]);
    m.extend([0x35, 0x35, 0x35, 0]);
    m.extend([0x03, 0xE8, 0x03, 0xE8, 0x03, 0xE8, 0, 0]);
    m.extend([0x80, 0x80, 0x80, 0]);
    m.extend([0; 23]);
    m
}

/// The status of `count` fans (as the receiver counts them) of type `code`.
fn status(count: u8, code: u8) -> Vec<u8> {
    let mut m = golden_status();
    m[20] = count;
    m[25..29].fill(0);
    m[25..25 + usize::from(count % 10).min(4)].fill(code);
    m
}

/// How many TL FLEX fans a status names, if nothing in it is odd.
fn fans_of(status: &[u8]) -> Option<usize> {
    let group = Status::parse(status)?.group(model(0x0101)).ok()?;
    Some(usize::from(group.fans()))
}

#[derive(Default)]
struct State {
    status: Vec<u8>,
    /// The commands it doesn't answer, and how many more messages it misses.
    mute: Vec<u8>,
    misses: usize,
    /// Byte 1 of its answer to duties: 0 when it takes them.
    verdict: u8,
    /// Replies of other commands, before each of its own.
    chatter: Vec<Vec<u8>>,
    /// Messages fail, or lose their last byte.
    lost: bool,
    short: bool,
    /// Reads that fail before the next one works.
    broken: u32,
    /// Unplugged, as messages and as reads find out.
    gone: bool,
    cut: bool,
    /// The least a read has to wait, in ms, for the answer that is on its way.
    coming: i32,
    /// How many TL FLEX fans the driver was told of, how many fans of any kind the last
    /// status names, what they run at, and duties they may not get.
    told: usize,
    named: usize,
    runs: [u8; 4],
    wrong: Vec<Vec<u8>>,
}

/// A receiver, which answers through a [`MockIo`], and who else may drive its fans.
#[derive(Clone)]
struct Fake {
    io: MockIo,
    state: Arc<Mutex<State>>,
    reach: &'static Reach,
}

impl HidIo for Fake {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let mut s = self.state.lock().unwrap();
        if s.gone || s.lost {
            let gone = s.gone.then_some(DeviceError::Disconnected);
            return Err(gone.unwrap_or(DeviceError::Timeout));
        }
        if s.short {
            return Ok(LEN - 1);
        }
        for other in &s.chatter {
            self.io.push_reply(other.clone());
        }
        // Section 8 gives the status 300 ms and the others 100; colours aren't waited for.
        s.coming = match data[0] {
            0x12 => 250,
            0x11 => 0,
            _ => 80,
        };
        if data[0] == 0x13 {
            let (used, rest) = data[1..].split_at(s.told);
            // One of another kind only gets full speed.
            let other = s.named.saturating_sub(s.told);
            let fine = |(k, &d): (usize, &u8)| d == 0 || (d == 255 && k < other);
            if used.iter().any(|&d| d < 28) || !rest.iter().enumerate().all(fine) {
                s.wrong.push(data[1..5].to_vec());
            }
            if s.verdict == 0 {
                s.runs.copy_from_slice(&data[1..5]);
            }
        }
        if s.misses > 0 {
            s.misses -= 1;
        } else if !s.mute.contains(&data[0]) {
            self.io.push_reply(match data[0] {
                0x10 => msg(b"\x10\0\x002026-01-02 V1.05"),
                0x12 => s.status.clone(),
                0x13 => msg(&[0x13, s.verdict]),
                command => msg(&[command]),
            });
        }
        self.io.write(data)
    }
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        let mut s = self.state.lock().unwrap();
        if s.cut {
            return Err(DeviceError::Disconnected);
        }
        if s.broken > 0 {
            s.broken -= 1;
            return Err(DeviceError::Io("a bus error".into()));
        }
        if timeout_ms < s.coming {
            return Err(DeviceError::Timeout);
        }
        s.coming = 0;
        let n = self.io.read_timeout(buf, timeout_ms)?;
        if timeout_ms > 0 && buf[0] == 0x12 {
            s.told = fans_of(buf).unwrap_or(s.told);
            let count = usize::from(buf[20] % 10);
            s.named = if buf[19] == 0 && count <= 4 { count } else { 0 };
        }
        Ok(n)
    }
    fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
        panic!("no feature reports")
    }
    fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
        panic!("no feature reports")
    }
}

impl Fake {
    /// With a wireless controller on USB that Candela hasn't opened.
    fn new(status: Vec<u8>) -> Self {
        let fake = Self {
            io: MockIo::new(),
            state: Arc::default(),
            reach: Box::leak(Box::new(Reach::new(|| Some(true)))),
        };
        fake.set(|s| s.status = status);
        fake
    }
    fn set(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state.lock().unwrap());
    }
    fn connect(&self, pid: u16) -> Result<FlexFans<Fake>, String> {
        FlexFans::connect(self.clone(), model(pid), "usb 1-4", self.reach)
    }
    /// Opened and started, with what that sent taken off.
    fn open(&self, pid: u16) -> FlexFans<Fake> {
        let mut d = self.connect(pid).unwrap();
        d.start().unwrap();
        self.take();
        d
    }
    /// What was sent since the last look.
    fn take(&self) -> Vec<Vec<u8>> {
        let sent = self.io.writes();
        self.io.clear();
        sent
    }
    /// The duties among it.
    fn duties(&self) -> Vec<Vec<u8>> {
        let sent = self.take().into_iter();
        sent.filter(|m| m[0] == 0x13)
            .map(|m| m[1..5].to_vec())
            .collect()
    }
}

/// How the service lets go of the fans (`exit`: the speed to leave them at) and the
/// device.
fn let_go(d: &mut FlexFans<Fake>, exit: Option<f32>) {
    if let Some(percent) = exit {
        let _ = d.set_fan("fans", FanSet::Duty(percent));
    }
    let _ = d.set_fan("fans", FanSet::Release);
    let _ = d.stop();
}

fn model(pid: u16) -> &'static Model {
    MODELS.iter().find(|m| m.pid == pid).unwrap()
}

/// A group of `count` fans on the receiver `pid`.
fn group(pid: u16, count: u8, code: u8) -> Group {
    let status = Status::parse(&status(count, code)).unwrap();
    status.group(model(pid)).unwrap()
}

/// Every model with a type code of its fans, its floor of 255 and its lowest percent.
const EVERY: [(u16, u8, u8, f32); 7] = [
    (0x0101, 53, 28, 11.0),
    (0x0102, 51, 28, 11.0),
    (0x0103, 45, 26, 10.0),
    (0x0104, 43, 26, 10.0),
    (0x0105, 63, 20, 8.0),
    (0x0106, 59, 36, 14.0),
    (0x0107, 126, 26, 10.0),
];

fn unsupported<T>(r: DeviceResult<T>) -> bool {
    matches!(r, Err(DeviceError::Unsupported(_)))
}

fn disconnected<T>(r: DeviceResult<T>) -> bool {
    matches!(r, Err(DeviceError::Disconnected))
}

/// Section 13, byte for byte.
#[test]
fn golden_packets() {
    let (version, asked) = (msg(&[0x10]), msg(&[0x12]));

    // Opening and starting send nothing else.
    let fake = Fake::new(status(4, 53));
    let mut d = fake.connect(0x0101).unwrap();
    assert_eq!(fake.take(), [asked.clone(), version]);
    d.start().unwrap();
    assert_eq!(fake.take(), [msg(&[0x12])]);
    d.set_fan("fans", FanSet::Duty(50.0)).unwrap();
    assert_eq!(fake.take(), [asked, msg(&[0x13, 0x80, 0x80, 0x80, 0x80])]);

    let fake = Fake::new(status(4, 59));
    let mut d = fake.open(0x0106);
    d.set_fan("fans", FanSet::Duty(10.0)).unwrap();
    assert_eq!(fake.take()[1], msg(&[0x13, 0x24, 0x24, 0x24, 0x24]));

    let fake = Fake::new(status(1, 63));
    let mut d = fake.open(0x0105);
    d.write_frame(&[Rgb::new(255, 0, 0); 9]).unwrap();
    let mut red = vec![0x11, 0x00, 0x09, 0x02];
    red.extend([0xFF, 0x00, 0x00].repeat(9));
    assert_eq!(fake.take(), [msg(&red)]);

    // Section 13's frame of one TL FLEX fan, built as before. Since the third check
    // the TL FLEX gets no colours by cable: the gate refuses it, and nothing goes out.
    let mut first = vec![0x11, 0x00, 0x14, 0x00];
    first.extend([0x00, 0x00, 0xFF].repeat(20));
    let mut second = vec![0x11, 0x14, 0x06, 0x02];
    second.extend([0x00, 0x00, 0xFF].repeat(6));
    let blue = wire::frame(&[0x00, 0x00, 0xFF].repeat(26));
    let built: Vec<Vec<u8>> = blue.iter().map(|m| m.to_vec()).collect();
    assert_eq!(built, [first, msg(&second)]);
    let tl = group(0x0101, 1, 53);
    assert!(blue.iter().all(|m| wire::allowed(m, Some(&tl)).is_err()));
    let fake = Fake::new(status(1, 53));
    let mut d = fake.open(0x0101);
    d.write_frame(&[Rgb::new(0, 0, 255); 26]).unwrap();
    assert!(fake.take().is_empty());
}

#[test]
fn the_golden_status_says_who_the_fans_are() {
    assert_eq!(golden_status().len(), LEN);
    let fake = Fake::new(golden_status());
    let mut d = fake.open(0x0101);
    let info = d.info().clone();
    assert_eq!(info.id, "lianli_flex_usb:43a8:0101:010203040506");
    assert_eq!(info.name, "UNI FAN TL FLEX · 3 fans (…04:05:06)");
    assert_eq!(info.firmware.as_deref(), Some("2026-01-02 V1.05"));
    assert_eq!(info.serial.as_deref(), Some("01:02:03:04:05:06"));
    // No colours by cable on `0101` (third check): no zones, though the fans' drawing
    // is known.
    assert!(d.zones().is_empty() && d.drawing().is_none());
    assert_eq!((d.shape.zones.len(), d.shape.drawing.leds.len()), (3, 78));

    d.set_fan("fans", FanSet::Duty(50.0)).unwrap();
    let reading = &d.fan_readings()[0];
    assert_eq!((reading.rpm, reading.duty), (Some(1000), Some(50.0)));

    // Flags share bytes with the speeds, and a fan that stands still shows.
    let mut flagged = golden_status();
    flagged[29] |= 0xF0;
    flagged[33..35].fill(0);
    assert!(!d.status.follows_board);
    fake.set(|s| s.status = flagged);
    assert_eq!(d.fan_readings()[0].rpm, Some(0));
    assert!(d.status.follows_board);
    // No colours by cable on `0101`, so nothing to warn about.
    assert_eq!(d.warning(), None);

    // The version's other form, and none.
    assert_eq!(wire::version(&msg(&[0x10, 1, 4])).as_deref(), Some("260"));
    assert_eq!(wire::version(&msg(&[0x10])), None);
    assert_eq!(wire::version(&[0x10, 1]), None);
}

#[test]
fn the_receivers_are_the_described_ones() {
    assert_eq!(SUPPORTED.len(), MODELS.len());
    for ((entry, model), every) in SUPPORTED.iter().zip(&MODELS).zip(EVERY) {
        assert_eq!((entry.vid, entry.pid), (0x43A8, Some(model.pid)));
        assert_eq!(entry.name, format!("{} (USB cable)", model.family.name()));
        assert!(entry.experimental);
        assert_eq!((model.pid, f32::from(model.lowest)), (every.0, every.3));
    }
    assert!(MODELS.iter().all(|m| m.pid != 0x0108));
}

#[test]
fn no_model_goes_below_its_floor() {
    for (pid, code, floor, lowest) in EVERY {
        for count in 1..=4u8 {
            let fake = Fake::new(status(count, code));
            let mut d = fake.open(pid);
            let channels = d.fan_channels();
            let ch = &channels[0];
            assert_eq!((channels.len(), ch.fans, ch.min_duty), (1, count, lowest));
            assert!(!ch.can_stop && !ch.can_hand_back && ch.keeps_without_power);
            let low = [-1.0, 0.0, 0.4, 1.0, 2.4, 5.0, lowest - 1.0, lowest];
            for percent in low {
                d.set_fan("fans", FanSet::Duty(percent)).unwrap();
            }
            d.set_fan("fans", FanSet::Duty(f32::NAN)).unwrap();
            d.set_fan("fans", FanSet::Duty(1000.0)).unwrap();
            let all = |duty: u8| {
                let slot = |i| if i < usize::from(count) { duty } else { 0 };
                (0..4).map(slot).collect::<Vec<u8>>()
            };
            let mut want = vec![all(floor); low.len()];
            want.extend([all(255), all(255)]);
            assert_eq!(fake.duties(), want, "{pid:04x}, {count} fans");
        }
        let g = group(pid, 4, code);
        assert!((0..=1000).all(|p| g.duty(p as f32 / 10.0) >= floor));
    }
}

/// Section 11, and everything else that isn't described.
#[test]
fn nothing_else_can_go_out() {
    let forbidden = [
        0x15, 0x14, 0x18, 0x19, 0x17, 0x0E, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x29,
        0x0B, 0x0A, 0x08, 0x16,
    ];
    for (pid, code, floor, _) in EVERY {
        for count in [1, 2, 3, 4, 11, 12, 13, 14] {
            let g = group(pid, count, code);
            let fans = usize::from(g.fans());
            let pass = |m: &[u8]| wire::allowed(m, Some(&g)).is_ok();
            let duties = g.duties(255);
            let leds = lianli_wireless::fan_model(code, 1, false).unwrap().1.zones[0].led_count;
            let black = vec![Rgb::new(0, 0, 0); leds * fans];
            let colors = wire::frame(&lianli_wireless::fan_bytes(
                g.model().family,
                &black,
                g.right(),
            ));
            // Colours only where a public driver streams them (third check).
            let streams = g.model().streams;
            assert_eq!(streams, [0x0105, 0x0107].contains(&pid));
            assert!(pass(&duties) && colors.iter().all(|m| pass(m) == streams));

            // Any other command, whatever it carries. Bare, only the two requests pass.
            for command in 0..=255u8 {
                let requests = [0x10, 0x12].contains(&command);
                assert_eq!(pass(&msg(&[command])), requests, "{command:02x}");
                let m = [&[command], &duties[1..]].concat();
                assert_eq!(pass(&m), command == 0x13, "{command:02x}");
                let m = [&[command], &colors[0][1..]].concat();
                assert_eq!(pass(&m), command == 0x11 && streams, "{command:02x}");
                assert!(!forbidden.contains(&command) || !requests);
            }

            // Duties: nothing below the floor, 0 and 6 among them, in any used slot, and
            // nothing in the others.
            for duty in 0..=255u8 {
                let fine = duty >= floor && (code != 126 || !(153..=155).contains(&duty));
                for slot in 1..=4 {
                    let mut m = duties;
                    m[slot] = duty;
                    let fine = if slot <= fans { fine } else { duty == 0 };
                    assert_eq!(pass(&m), fine, "{pid:04x}: {duty} in slot {slot}");
                }
            }
            assert!(!pass(&msg(&[0x13, 6, 6, 6, 6])));

            // One byte more anywhere, another length, or fans nobody knows.
            for at in 5..LEN {
                let mut m = duties;
                m[at] = 1;
                assert!(!pass(&m), "byte {at}");
                assert!(!pass(&{
                    let mut m = msg(&[0x12]);
                    m[at] = 1;
                    m
                }));
            }
            assert!(!pass(&duties[..63]) && !pass(&[&duties[..], &[0]].concat()) && !pass(&[]));
            assert!(wire::allowed(&duties, None).is_err());
            assert!(wire::allowed(&colors[0], None).is_err());

            // Colours: only the parts of this group's frame, where it streams. (The SL
            // FLEX's power limit stays in the gate, though it gets no colours now.)
            for (k, good) in colors.iter().enumerate().filter(|_| streams) {
                for at in 1..4 {
                    for value in (0..=255u8).filter(|&v| v != good[at]) {
                        let mut m = *good;
                        m[at] = value;
                        // (Another message of the frame is as good: they're all dark.)
                        assert_eq!(
                            pass(&m),
                            colors.contains(&m),
                            "message {k}, byte {at}: {value}"
                        );
                    }
                }
                for at in 4 + 3 * usize::from(good[2])..LEN {
                    let mut m = *good;
                    m[at] = 1;
                    assert!(!pass(&m), "message {k}, byte {at}");
                }
                if g.model().family == lianli_wireless::Family::SlFlex {
                    let mut m = *good;
                    m[4..7].copy_from_slice(&[200, 200, 200]);
                    assert!(pass(&m));
                    m[5] = 201;
                    assert!(!pass(&m), "above the power limit");
                }
            }
        }
    }
}

/// The driver has one way to send, and what the list above refuses doesn't pass it.
#[test]
fn what_is_refused_is_not_written() {
    let fake = Fake::new(status(2, 53));
    let mut d = fake.open(0x0101);
    let low = |head: &[u8]| Message::try_from(msg(head)).unwrap();
    let bare = (0..=255u8).map(|command| low(&[command]));
    let duties = [[27, 28, 0, 0], [6; 4], [28, 28, 28, 0], [28, 28, 0, 0]];
    let duties = duties.map(|[a, b, c, d]| low(&[0x13, a, b, c, d]));
    let mut written = Vec::new();
    for m in bare.chain(duties) {
        let sent = d.link.send(&m);
        assert_eq!(sent.is_ok(), fake.take() == [m], "{:02x?}", &m[..5]);
        written.extend(sent.ok().map(|()| m[..3].to_vec()));
    }
    assert_eq!(written, [[0x10, 0, 0], [0x12, 0, 0], [0x13, 28, 28]]);
    // Without fans that are known, no duty at all.
    d.link.group = None;
    assert!(d.link.send(&low(&[0x13, 255, 255])).is_err() && fake.take().is_empty());
}

/// On the CL FLEX since the third check (it was the TL FLEX's, which gets no colours by
/// cable now: see the end).
#[test]
fn nothing_goes_out_before_colours_and_a_chosen_speed() {
    let fake = Fake::new(status(3, 126));
    let mut d = fake.open(0x0107);
    for _ in 0..5 {
        d.keepalive().unwrap();
        let reading = &d.fan_readings()[0];
        assert_eq!((reading.rpm, reading.duty), (None, None));
    }
    d.set_fan("fans", FanSet::Release).unwrap();
    assert!(unsupported(d.set_fan("fans", FanSet::Hardware)));
    assert!(unsupported(d.set_fan("fan1", FanSet::Duty(50.0))));
    d.stop().unwrap();
    assert!(fake.take().is_empty());
    // The last frame again while it stands still; at the end it stays.
    d.write_frame(&[Rgb::new(9, 9, 9); 72]).unwrap();
    let frame = fake.take();
    assert_eq!(frame.len(), 4);
    d.keepalive().unwrap();
    assert_eq!(fake.take(), frame);
    d.stop().unwrap();
    assert!(fake.take().is_empty());
    assert!(d.write_frame(&[Rgb::new(9, 9, 9); 71]).is_err());
    assert!(fake.take().is_empty());
    // An old one isn't shown after a start.
    d.start().unwrap();
    d.keepalive().unwrap();
    assert_eq!(fake.take(), [msg(&[0x12])]);
    // The service takes half of this for its pace: about once a second (section 7).
    assert_eq!(d.capabilities().keepalive_ms, Some(2000));
    // The TL FLEX: no colours, so no frame to send again either.
    let fake = Fake::new(status(3, 53));
    let mut d = fake.open(0x0101);
    for _ in 0..3 {
        d.write_frame(&[Rgb::new(9, 9, 9); 78]).unwrap();
        d.keepalive().unwrap();
    }
    assert!(fake.take().is_empty());
    let caps = d.capabilities();
    assert_eq!((caps.output, caps.keepalive_ms), (OutputMode::EffectsOnly, None));
}

/// Third check: live colours by cable only on `0105` and `0107`, where a public driver
/// streams them. The five others get none: no zones, nothing sent, and the gate
/// refuses them.
#[test]
fn colours_by_cable_only_on_the_p28_v2_and_the_cl_flex() {
    for (pid, code, _, _) in EVERY {
        let streams = matches!(pid, 0x0105 | 0x0107);
        let fake = Fake::new(status(2, code));
        let mut d = fake.open(pid);
        assert_eq!(d.zones().is_empty(), !streams, "{pid:04x}");
        assert_eq!(d.drawing().is_some(), streams, "{pid:04x}");
        let caps = d.capabilities();
        assert_eq!(caps.output == OutputMode::EffectsOnly, !streams, "{pid:04x}");
        let leds = d.shape.drawing.leds.len();
        d.write_frame(&vec![Rgb::new(1, 2, 3); if streams { d.total_leds() } else { leds }])
            .unwrap();
        let sent = fake.take();
        assert_eq!(sent.iter().any(|m| m[0] == 0x11), streams, "{pid:04x}: {sent:02x?}");
        // Whatever the driver does, the gate lets no colour message out there.
        let g = group(pid, 2, code);
        let colors = wire::frame(&vec![1; 3 * leds]);
        assert_eq!(colors.iter().all(|m| wire::allowed(m, Some(&g)).is_ok()), streams);
        let mut m = msg(&[0x11, 0, 1, 2, 9, 9, 9]);
        if !streams {
            assert!(d.link.send(&Message::try_from(&m[..]).unwrap()).is_err());
            m[3] = 0;
            assert!(d.link.send(&Message::try_from(&m[..]).unwrap()).is_err());
            assert!(fake.take().is_empty());
        }
        // Fan speed by cable stays on all seven.
        d.set_fan("fans", FanSet::Duty(50.0)).unwrap();
        assert_eq!(fake.duties(), [[128, 128, 0, 0]], "{pid:04x}");
        // Lighting that follows the motherboard is a warning while the status says so.
        assert_eq!(d.warning(), None);
        let mut synced = status(2, code);
        synced[29] |= 0x40;
        fake.set(|s| s.status = synced);
        d.fan_readings();
        assert_eq!(d.warning().as_deref(), streams.then_some(lianli_wireless::MB_LIGHT), "{pid:04x}");
        fake.set(|s| s.status = status(2, code));
        d.fan_readings();
        assert_eq!(d.warning(), None, "{pid:04x}: gone once sync is off");
    }
}

#[test]
fn a_held_speed_is_refreshed_and_ends_safely() {
    let fake = Fake::new(status(2, 53));
    let mut d = fake.open(0x0101);
    for _ in 0..3 {
        d.set_fan("fans", FanSet::Duty(40.0)).unwrap();
        assert_eq!(d.fan_readings()[0].duty, Some(40.0));
    }
    assert_eq!(fake.duties(), vec![vec![102, 102, 0, 0]; 3]);
    // The service leaves them at the speed for the end, and nothing follows.
    d.set_fan("fans", FanSet::Duty(100.0)).unwrap();
    d.set_fan("fans", FanSet::Release).unwrap();
    assert_eq!(fake.duties(), [[255, 255, 0, 0]]);
    d.fan_readings();
    d.stop().unwrap();
    assert!(fake.take().is_empty());
    // Not let go of: full speed.
    d.start().unwrap();
    d.set_fan("fans", FanSet::Duty(20.0)).unwrap();
    fake.take();
    d.stop().unwrap();
    assert_eq!(fake.take(), [msg(&[0x13, 255, 255])]);
    d.stop().unwrap();
    assert!(fake.take().is_empty());
    // Nor does a start in between make it forget them, not even one that fails.
    d.set_fan("fans", FanSet::Duty(20.0)).unwrap();
    d.start().unwrap();
    fake.set(|s| s.lost = true);
    assert!(d.start().is_ok() && d.set_fan("fans", FanSet::Duty(20.0)).is_err());
    fake.set(|s| s.lost = false);
    fake.take();
    d.stop().unwrap();
    assert_eq!(fake.take(), [msg(&[0x13, 255, 255])]);
}

/// What the emergency service does with a cable it opened afresh (never started):
/// full speed (nothing can take the fans over), the readings, the release. The status,
/// the duty for every fan, the status for the reading; nothing else.
#[test]
fn the_emergency_service_rescues_the_fans_with_one_set() {
    let fake = Fake::new(status(2, 53));
    let mut d = fake.connect(0x0101).unwrap();
    assert!(d.fan_channels().iter().all(|c| c.rescued_by == candela_core::RescueBy::OneSet));
    fake.take();
    let done = d.rescue_fans(&[("fans".to_string(), FanSet::Duty(100.0))]);
    assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
    assert_eq!(fake.take(), [msg(&[0x12]), msg(&[0x13, 255, 255]), msg(&[0x12])]);
    drop(d);
    assert!(fake.take().is_empty(), "nothing when it is closed");
}

#[test]
fn a_speed_that_was_not_taken_is_an_error_and_goes_out_again() {
    let fake = Fake::new(status(1, 53));
    let mut d = fake.open(0x0101);
    for (mute, verdict) in [(vec![], 1), (vec![0x13], 0)] {
        fake.set(|s| (s.mute, s.verdict) = (mute, verdict));
        for _ in 0..2 {
            assert!(d.set_fan("fans", FanSet::Duty(50.0)).is_err());
            assert_eq!(d.fan_readings()[0].duty, None);
        }
        // Let go of meanwhile, it goes out one last time. At the stop there is no more
        // time to try: full speed, and then nothing.
        assert!(d.set_fan("fans", FanSet::Release).is_err());
        assert_eq!(fake.duties(), vec![vec![128, 0, 0, 0]; 3]);
        assert!(d.stop().is_err() && d.stop().is_err());
        assert_eq!(fake.duties(), [[255, 0, 0, 0]; 2]);
        fake.set(|s| (s.mute, s.verdict) = (vec![], 0));
        d.set_fan("fans", FanSet::Duty(50.0)).unwrap();
        assert_eq!(d.fan_readings()[0].duty, Some(50.0));
        d.set_fan("fans", FanSet::Release).unwrap();
        fake.take();
    }
}

#[test]
fn without_a_status_the_speed_still_goes_out() {
    let fake = Fake::new(status(2, 53));
    let mut d = fake.connect(0x0101).unwrap();
    fake.take();
    // Not at the start, not before the first duty, not for the speeds.
    fake.set(|s| s.mute = vec![0x12]);
    d.start().unwrap();
    let (asked, half) = (msg(&[0x12]), msg(&[0x13, 128, 128]));
    d.set_fan("fans", FanSet::Duty(50.0)).unwrap();
    assert_eq!(d.fan_readings()[0].rpm, None);
    let sent = [&asked, &asked, &half, &asked].map(Vec::clone);
    assert_eq!(fake.take(), sent);
    // It isn't asked again right away.
    for _ in 0..3 {
        d.set_fan("fans", FanSet::Duty(50.0)).unwrap();
        assert_eq!(d.fan_readings()[0].rpm, None);
    }
    assert_eq!(fake.take(), vec![half; 3]);
    fake.set(|s| s.mute.clear());
    d.read_again = Some(Instant::now());
    assert_eq!(d.fan_readings()[0].rpm, Some(1000));
    // Unplugged is another matter.
    fake.set(|s| s.gone = true);
    assert!(disconnected(d.start()));
}

#[test]
fn a_changed_group_is_opened_afresh_with_every_fan_at_the_speed() {
    // A fan added, and the receiver now at the right end.
    for (now, all) in [(3, 3), (12, 2)] {
        let fake = Fake::new(status(2, 53));
        let mut d = fake.open(0x0101);
        d.write_frame(&[Rgb::new(1, 1, 1); 52]).unwrap();
        d.set_fan("fans", FanSet::Duty(50.0)).unwrap();
        fake.set(|s| s.status = status(now, 53));
        d.fan_readings();
        fake.take();
        // Its lighting no longer fits: the service opens the device afresh.
        assert!(disconnected(d.keepalive()));
        assert!(fake.take().is_empty());
        assert!(disconnected(d.set_fan("fans", FanSet::Duty(100.0))));
        d.set_fan("fans", FanSet::Release).unwrap();
        d.stop().unwrap();
        assert_eq!(fake.take(), [msg(&[&[0x13], &[255; 3][..all]].concat())]);
        assert!(disconnected(d.start()));
        // Changed before a speed was chosen: noticed at the first one.
        let fake = Fake::new(status(2, 53));
        let mut d = fake.open(0x0101);
        fake.set(|s| s.status = status(now, 53));
        assert!(disconnected(d.set_fan("fans", FanSet::Duty(50.0))));
        assert_eq!(fake.take()[1], msg(&[&[0x13], &[128; 3][..all]].concat()));
    }
}

/// Statuses nothing may go out for: another receiver, a fan without a type, no fans by
/// type or by number, other fans.
fn odd() -> [Vec<u8>; 6] {
    let good = status(2, 53);
    let change = |at: usize, to: u8| {
        let mut m = good.clone();
        m[at] = to;
        m
    };
    [(6, 7), (26, 0), (19, 1), (20, 0), (20, 5), (26, 59)].map(|(at, to)| change(at, to))
}

/// Nobody could speed the fans up any more, so they get full speed first.
#[test]
fn an_odd_status_means_full_speed_once_and_then_nothing() {
    let full = [255, 255, 0, 0];
    for odd in odd() {
        let fake = Fake::new(status(2, 53));
        let mut d = fake.open(0x0101);
        d.write_frame(&[Rgb::new(1, 1, 1); 52]).unwrap();
        // Held at a low speed, and it shows with the fans' speeds.
        d.set_fan("fans", FanSet::Duty(11.0)).unwrap();
        fake.take();
        fake.set(|s| s.status = odd.clone());
        d.fan_readings();
        assert_eq!(fake.duties(), [full]);
        for _ in 0..3 {
            assert!(disconnected(d.keepalive()));
            assert!(disconnected(d.set_fan("fans", FanSet::Duty(100.0))));
        }
        let_go(&mut d, Some(40.0));
        assert!(fake.take().iter().all(|m| *m == msg(&[0x12])));
        // It was only a slip: the speed goes out again.
        fake.set(|s| s.status = status(2, 53));
        d.set_fan("fans", FanSet::Duty(11.0)).unwrap();
        assert_eq!(fake.duties(), [[28, 28, 0, 0]]);

        // Not taken at first: until it is, at the latest when the service lets go.
        fake.set(|s| (s.status, s.verdict) = (odd.clone(), 1));
        d.fan_readings();
        assert!(d.set_fan("fans", FanSet::Release).is_err());
        fake.set(|s| s.verdict = 0);
        fake.take();
        d.stop().unwrap();
        assert_eq!(fake.take(), [msg(&[0x13, 255, 255])]);
        // Unless the status is right again by then: it is asked for before each duty.
        fake.set(|s| s.status = status(2, 53));
        d.set_fan("fans", FanSet::Duty(11.0)).unwrap();
        fake.set(|s| (s.status, s.verdict) = (odd.clone(), 1));
        d.fan_readings();
        fake.set(|s| (s.status, s.verdict) = (status(2, 53), 0));
        fake.take();
        d.set_fan("fans", FanSet::Duty(50.0)).unwrap();
        assert_eq!(fake.take(), [msg(&[0x12]), msg(&[0x13, 128, 128])]);

        // Nothing held so far, and it shows at the first duty or at the start already.
        for at_start in [false, true] {
            let fake = Fake::new(status(2, 53));
            let mut d = fake.connect(0x0101).unwrap();
            if at_start {
                fake.set(|s| s.status = odd.clone());
            }
            d.start().unwrap();
            fake.set(|s| s.status = odd.clone());
            if at_start {
                // Time for a speed to be asked for. Without one, nothing goes out.
                d.write_frame(&[Rgb::new(1, 1, 1); 52]).unwrap();
                d.keepalive().unwrap();
                assert!(fake.take().iter().all(|m| m[0] == 0x10 || m[0] == 0x12));
            }
            assert!(disconnected(d.set_fan("fans", FanSet::Duty(11.0))));
            assert_eq!(fake.duties(), [full]);
            let_go(&mut d, Some(11.0));
            assert!(fake.duties().is_empty());
            // That time is over: the service opens it afresh.
            d.read_again = Some(Instant::now());
            assert!(disconnected(d.keepalive()));
        }
    }
}

#[test]
fn what_is_not_described_is_left_alone() {
    let mut typed = status(2, 53);
    typed[19] = 65;
    let mut nameless = status(2, 53);
    nameless[1..7].fill(0);
    let mut mixed = status(2, 53);
    mixed[26] = 59;
    let cases = [
        (typed, "device type 65"),
        (nameless, "no address"),
        (mixed, "other fans"),
        // The LCD model's fans on the plain model's receiver.
        (status(2, 51), "other fans"),
        (status(2, 0), "other fans"),
        (status(0, 53), "0 fans"),
        (status(5, 53), "5 fans"),
        (status(10, 53), "0 fans"),
        (status(15, 53), "5 fans"),
        (status(255, 53), "245 fans"),
        (status(2, 53)[..41].to_vec(), "unreadable"),
    ];
    for (reply, why) in cases {
        let tries = if why == "unreadable" { 3 } else { 1 };
        let fake = Fake::new(reply);
        let said = fake.connect(0x0101).err().unwrap();
        assert!(said.contains(why), "{said}");
        assert_eq!(fake.take(), vec![msg(&[0x12]); tries], "{why}");
    }
}

#[test]
fn one_lost_answer_does_not_keep_the_cable_shut() {
    let fake = Fake::new(status(2, 53));
    for (misses, asked) in [(0, 1), (1, 2), (2, 3), (9, 3)] {
        fake.set(|s| s.misses = misses);
        let opened = fake.connect(0x0101);
        assert_eq!(opened.is_ok(), misses < 3);
        assert!(opened.err().is_none_or(|e| e.contains("timed out")));
        let questions = fake.take().into_iter().filter(|m| m[0] == 0x12);
        assert_eq!(questions.count(), asked);
    }
    // Without a version it opens all the same.
    fake.set(|s| (s.misses, s.mute) = (0, vec![0x10]));
    assert_eq!(fake.connect(0x0101).unwrap().info().firmware, None);
}

/// `status` of a group bound to the controller `master`.
fn bound(mut status: Vec<u8>, master: Mac) -> Vec<u8> {
    status[7..13].copy_from_slice(&master);
    status
}

const MASTER: Mac = [0xF1; 6];

#[test]
fn the_cable_is_silent_only_while_somebody_drives_the_fans_by_radio() {
    let (other, none) = ([0xF2; 6], [0; 6]);
    // The device Candela's radio drives, whether another program may use the
    // controller, and the controller the group says it is bound to.
    for (driven, elsewhere, master, why) in [
        (Some(ADDRESS), false, MASTER, Some("Driven through")),
        (Some(ADDRESS), true, none, Some("Driven through")),
        (Some(other), false, MASTER, None),
        (None, false, MASTER, None),
        (None, true, MASTER, Some("handed back")),
        (None, true, none, None),
    ] {
        let fake = Fake::new(bound(status(2, 53), master));
        fake.reach.elsewhere(elsewhere);
        if let Some(address) = driven {
            fake.reach.driven(address, Instant::now());
        }
        // Who it is has to be asked; nothing else.
        let mut d = fake.connect(0x0101).unwrap();
        assert_eq!(fake.take().len(), 1 + usize::from(why.is_none()));
        d.start().unwrap();
        d.write_frame(&[Rgb::new(1, 1, 1); 52]).unwrap();
        d.keepalive().unwrap();
        d.fan_readings();
        let set = d.set_fan("fans", FanSet::Duty(30.0));
        assert_eq!(
            (unsupported(set), fake.take().is_empty()),
            (why.is_some(), why.is_some())
        );
        let said = d.warning();
        assert_eq!(said.is_some(), why.is_some());
        assert!(said.is_none_or(|w| w.contains(why.unwrap()) && w.contains("by cable")));
    }
}

/// Both ways as Candela opens them. What drives the fans changes without a new look for
/// the cable, and the fans never keep a low speed over it.
#[test]
fn the_cable_takes_over_and_gives_way_by_itself() {
    // On the CL FLEX since the third check (it was the TL FLEX's, which gets no colours
    // by cable now).
    let fake = Fake::new(bound(status(2, 126), MASTER));
    let controller = |groups| lianli_wireless::test_devices(MASTER, groups, fake.reach);
    let both = [ADDRESS, [0xF2; 6]];
    let dark = [Rgb::new(0, 0, 0); 48];
    let silent = |d: &mut FlexFans<Fake>, why: &str| {
        assert!(d.warning().unwrap().contains(why));
        d.start().unwrap();
        d.write_frame(&dark).unwrap();
        d.keepalive().unwrap();
        assert!(unsupported(d.set_fan("fans", FanSet::Duty(30.0))));
        assert_eq!(d.fan_readings()[0].rpm, None);
        let_go(d, Some(30.0));
        assert!(fake.take().is_empty());
    };
    let drives = |d: &mut FlexFans<Fake>| {
        assert_eq!(d.warning(), None);
        d.keepalive().unwrap();
        d.set_fan("fans", FanSet::Duty(30.0)).unwrap();
        let sent = fake.take();
        assert!(
            sent.len() > 2 && sent[0][0] == 0x11,
            "the last frame: {sent:02x?}"
        );
        assert_eq!(sent[sent.len() - 2..], [msg(&[0x12]), msg(&[0x13, 77, 77])]);
    };
    // Full speed once it is taken, then nothing.
    let gives_way = |d: &mut FlexFans<Fake>| {
        d.fan_readings();
        assert!(fake.take().is_empty());
        fake.set(|s| s.verdict = 1);
        assert!(d.write_frame(&dark).is_err());
        fake.set(|s| s.verdict = 0);
        assert!(unsupported(d.set_fan("fans", FanSet::Duty(30.0))));
        assert_eq!(fake.take(), vec![msg(&[0x13, 255, 255]); 2]);
    };

    // Nobody has looked at the controller so far.
    let mut d = fake.connect(0x0107).unwrap();
    fake.take();
    silent(&mut d, "handed back");
    // Candela opens it, and starts its devices a little later.
    let mut radio = controller(&both);
    silent(&mut d, "handed back");
    radio.iter_mut().for_each(|w| w.start().unwrap());
    silent(&mut d, "Driven through");
    // Stopped, started, turned off.
    d.write_frame(&dark).unwrap();
    radio[0].stop().unwrap();
    drives(&mut d);
    radio[0].start().unwrap();
    gives_way(&mut d);
    let last = radio.pop();
    drop(radio);
    drives(&mut d);
    // The controller itself is handed back, or its module is turned off.
    drop(last);
    gives_way(&mut d);
    silent(&mut d, "handed back");
    // Candela opens it, but starts nothing: nothing is bound to it, or it is turned off.
    for groups in [&[][..], &both] {
        fake.reach.elsewhere(true);
        silent(&mut d, "handed back");
        d.write_frame(&dark).unwrap();
        drop(controller(groups));
        drives(&mut d);
        // Another look for devices, which opens it again, doesn't disturb the cable.
        let opened = controller(groups);
        d.set_fan("fans", FanSet::Duty(30.0)).unwrap();
        drop(opened);
        let_go(&mut d, Some(30.0));
        assert_eq!(fake.take(), vec![msg(&[0x13, 77, 77]); 2]);
    }
    // A speed the receiver hasn't taken yet doesn't go out again beside the radio's.
    fake.set(|s| s.verdict = 1);
    assert!(d.set_fan("fans", FanSet::Duty(40.0)).is_err());
    fake.set(|s| s.verdict = 0);
    fake.take();
    fake.reach.driven(ADDRESS, Instant::now());
    let_go(&mut d, None);
    assert_eq!(fake.take(), [msg(&[0x13, 255, 255])]);
}

/// Two TL FLEX fans held at 11 %, whose cable drops out before the service lets go of
/// them.
fn dropped_out() -> Fake {
    let fake = Fake::new(status(2, 53));
    let mut d = fake.open(0x0101);
    d.set_fan("fans", FanSet::Duty(11.0)).unwrap();
    fake.set(|s| s.gone = true);
    let_go(&mut d, Some(100.0));
    drop(d);
    fake.set(|s| s.gone = false);
    fake.take();
    fake
}

/// The receiver keeps the low speed over a drop-out, and by radio nobody has to end it.
#[test]
fn a_low_speed_from_before_a_drop_out_still_ends() {
    let full = [255, 255, 0, 0];
    // The radio has the fans when the cable is back. What was owed comes, or the next
    // speed, or only the end.
    let calls: [fn(&mut FlexFans<Fake>); 4] = [
        |d| let_go(d, Some(100.0)),
        |d| assert!(unsupported(d.set_fan("fans", FanSet::Duty(30.0)))),
        |d| d.keepalive().unwrap(),
        |d| d.stop().unwrap(),
    ];
    for call in calls {
        let fake = dropped_out();
        fake.reach.driven(ADDRESS, Instant::now());
        let mut d = fake.open(0x0101);
        call(&mut d);
        assert_eq!(fake.duties(), [full]);
        // Once it is taken, that is all.
        let_go(&mut d, Some(100.0));
        drop(d);
        let_go(&mut fake.open(0x0101), Some(100.0));
        assert!(fake.duties().is_empty());
    }
    // Nobody else has them: the speed to leave them at is what counts.
    let fake = dropped_out();
    let_go(&mut fake.open(0x0101), Some(40.0));
    assert_eq!(fake.duties(), [[102, 102, 0, 0]]);
    let mut d = fake.open(0x0101);
    fake.reach.driven(ADDRESS, Instant::now());
    let_go(&mut d, Some(40.0));
    assert!(fake.duties().is_empty());
    // The same without a new instance: the end failed too, and what is owed comes later.
    let fake = Fake::new(status(2, 53));
    let mut d = fake.open(0x0101);
    d.set_fan("fans", FanSet::Duty(11.0)).unwrap();
    fake.reach.driven(ADDRESS, Instant::now());
    fake.set(|s| s.lost = true);
    let_go(&mut d, Some(100.0));
    fake.set(|s| s.lost = false);
    fake.take();
    let_go(&mut d, Some(100.0));
    assert_eq!(fake.duties(), [full]);
}

/// Then nothing opens it any more.
#[test]
fn a_low_speed_ends_even_if_the_receiver_is_odd_when_it_is_back() {
    // (The first is another receiver.)
    for odd in &odd()[1..] {
        let fake = dropped_out();
        fake.set(|s| (s.status, s.verdict) = (odd.clone(), 1));
        // Until it takes it, and never again.
        for (verdict, sent) in [(1, 1), (0, 1), (0, 0)] {
            fake.set(|s| s.verdict = verdict);
            assert!(fake.connect(0x0101).is_err());
            assert_eq!(fake.duties(), vec![vec![255, 255, 0, 0]; sent]);
        }
    }
}

/// A fan of another kind makes the status odd too. It gets full speed with the others.
#[test]
fn full_speed_for_an_odd_status_is_for_an_added_fan_too() {
    let mut mixed = status(4, 53);
    mixed[28] = 45;
    let fake = Fake::new(status(3, 53));
    let mut d = fake.open(0x0101);
    d.set_fan("fans", FanSet::Duty(30.0)).unwrap();
    fake.take();
    fake.set(|s| s.status = mixed.clone());
    d.fan_readings();
    assert_eq!(fake.duties(), [[255; 4]]);
    // The same when it is opened again.
    let fake = dropped_out();
    fake.set(|s| s.status = mixed.clone());
    assert!(fake.connect(0x0101).is_err());
    assert_eq!(fake.duties(), [[255; 4]]);
    // A fan taken off, a number that can't be, or no fans at all: those known last.
    for (count, device) in [(1, 0), (0, 0), (5, 0), (4, 1)] {
        let mut fewer = status(count, 53);
        (fewer[25], fewer[19]) = (45, device);
        let fake = Fake::new(status(3, 53));
        let mut d = fake.open(0x0101);
        d.set_fan("fans", FanSet::Duty(30.0)).unwrap();
        fake.take();
        fake.set(|s| s.status = fewer);
        d.fan_readings();
        assert_eq!(fake.duties(), [[255, 255, 255, 0]]);
    }
}

/// Full speed goes out once per odd spell, not once and for all.
#[test]
fn full_speed_goes_out_again_for_the_next_odd_status() {
    let (full, bad) = ([255, 255, 0, 0], odd()[3].clone());
    let fake = Fake::new(status(2, 53));
    let mut d = fake.open(0x0101);
    let asked = |d: &mut FlexFans<Fake>, status: &[u8]| {
        fake.set(|s| s.status = status.to_vec());
        let taken = d.set_fan("fans", FanSet::Duty(40.0)).is_ok();
        (taken, fake.duties())
    };
    assert_eq!(asked(&mut d, &bad), (false, vec![full.to_vec()]));
    assert_eq!(asked(&mut d, &bad), (false, vec![]));
    // Right again, and left at 40 %. Then odd once more.
    assert!(asked(&mut d, &status(2, 53)).0);
    d.set_fan("fans", FanSet::Release).unwrap();
    assert_eq!(asked(&mut d, &bad), (false, vec![full.to_vec()]));
    // By radio in between, which may have slowed them down.
    fake.reach.driven(ADDRESS, Instant::now());
    assert!(unsupported(d.set_fan("fans", FanSet::Duty(40.0))));
    fake.reach.stopped(&ADDRESS);
    assert_eq!(asked(&mut d, &bad), (false, vec![full.to_vec()]));
}

#[test]
fn a_start_with_an_odd_status_lasts_five_seconds() {
    let fake = Fake::new(status(2, 53));
    let mut d = fake.connect(0x0101).unwrap();
    fake.set(|s| s.status = odd()[3].clone());
    let before = Instant::now();
    d.start().unwrap();
    let until = d.read_again.unwrap();
    assert!(until >= before + RETRY && until <= Instant::now() + RETRY);
    assert_eq!(RETRY.as_secs(), 5);
}

/// The LEDs of the frame last sent, in wire order.
fn shown(fake: &Fake) -> Vec<[u8; 3]> {
    leds_of(fake.take())
}

/// The LEDs that colour messages carry, in wire order.
fn leds_of(messages: impl IntoIterator<Item = impl AsRef<[u8]>>) -> Vec<[u8; 3]> {
    let mut leds = Vec::new();
    for m in messages {
        let m = m.as_ref();
        assert_eq!((m[0], usize::from(m[1])), (0x11, leds.len()));
        let colors = m[4..4 + 3 * usize::from(m[2])].chunks(3);
        leds.extend(colors.map(|c| <[u8; 3]>::try_from(c).unwrap()));
    }
    leds
}

#[test]
fn a_receiver_on_the_right_turns_only_sl_inf_fans_round() {
    for (pid, code, leds, turned) in [
        (0x0103, 45, 44, true),
        (0x0104, 43, 44, true),
        (0x0101, 53, 26, false),
        (0x0107, 126, 24, false),
        (0x0105, 63, 9, false),
    ] {
        for (count, turned) in [(2, false), (12, turned)] {
            let fake = Fake::new(status(count, code));
            let mut d = fake.open(pid);
            let colors: Vec<Rgb> = (0..2 * leds).map(|i| Rgb::new(i as u8, 1, 2)).collect();
            d.write_frame(&colors).unwrap();
            let first = |i: usize| if turned { (i + leds) % (2 * leds) } else { i };
            let want: Vec<[u8; 3]> = (0..2 * leds).map(|i| [first(i) as u8, 1, 2]).collect();
            // The frame as built; sent only where colours go by cable (third check:
            // `0105` and `0107`).
            let family = model(pid).family;
            let built = wire::frame(&lianli_wireless::fan_bytes(family, &colors, count > 10));
            assert_eq!(leds_of(built), want, "{pid:04x}, {count}");
            let sent = if model(pid).streams { want } else { Vec::new() };
            assert_eq!(shown(&fake), sent, "{pid:04x}, {count}");
            d.set_fan("fans", FanSet::Duty(50.0)).unwrap();
            assert_eq!(fake.duties(), [[128, 128, 0, 0]]);
        }
    }
}

/// Section 9's rows, and section 8's limit.
#[test]
fn sl_flex_fans_get_their_rows_and_no_more_than_600() {
    let fake = Fake::new(status(2, 59));
    let mut d = fake.open(0x0106);
    let mut colors: Vec<Rgb> = (0..52).map(|i| Rgb::new(i, 1, 2)).collect();
    colors[0] = Rgb::WHITE;
    colors[1] = Rgb::new(255, 255, 90);
    colors[2] = Rgb::new(255, 100, 246);
    // Built as before, but not sent: the SL FLEX gets no colours by cable since the
    // third check.
    d.write_frame(&colors).unwrap();
    assert!(fake.take().is_empty());
    let family = lianli_wireless::Family::SlFlex;
    let sent = leds_of(wire::frame(&lianli_wireless::fan_bytes(family, &colors, false)));
    assert_eq!(sent.len(), 104);
    assert_eq!(sent[..3], [[200, 200, 200], [255, 255, 90], [254, 99, 245]]);
    let led = |i: u8| [i, 1, 2];
    assert!((3..52).all(|i| sent[usize::from(i)] == led(i)));
    // The last fan's rows once more, then dark.
    assert_eq!(sent[52..78], sent[26..52]);
    assert!(sent[78..].iter().all(|led| *led == [0; 3]));
}

#[test]
fn replies_to_other_messages_are_skipped() {
    let fake = Fake::new(status(2, 53));
    let mut d = fake.open(0x0101);
    // Old answers to the same command, still waiting, and colours' on the way.
    fake.set(|s| s.chatter = vec![msg(&[0x11]); 3]);
    for _ in 0..2 {
        fake.io.push_reply(msg(&[0x13, 1]));
        d.set_fan("fans", FanSet::Duty(50.0)).unwrap();
    }
    assert_eq!(d.fan_readings()[0].rpm, Some(1000));
    // After a frame nothing is left waiting.
    d.write_frame(&[Rgb::new(1, 1, 1); 52]).unwrap();
    assert!(fake.io.replies.lock().unwrap().is_empty());
}

#[test]
fn failed_reads_cost_no_duty_and_failed_messages_are_errors() {
    let fake = Fake::new(status(2, 53));
    let mut d = fake.open(0x0101);
    // Every read that was waiting fails at once.
    fake.set(|s| s.broken = 16);
    for _ in 0..3 {
        d.set_fan("fans", FanSet::Duty(50.0)).unwrap();
    }
    assert_eq!(fake.duties(), vec![vec![128, 128, 0, 0]; 3]);
    // Half a message is none. (Frames on the CL FLEX: the TL FLEX gets no colours by
    // cable since the third check.)
    let cl_fake = Fake::new(status(2, 126));
    let mut cl = cl_fake.open(0x0107);
    let light = [Rgb::new(1, 1, 1); 48];
    fake.set(|s| s.short = true);
    cl_fake.set(|s| s.short = true);
    assert!(d.set_fan("fans", FanSet::Duty(50.0)).is_err() && cl.write_frame(&light).is_err());
    // A start asks, but doesn't need the answer.
    assert!(d.start().is_ok());
    // Unplugged after the last message of a frame.
    cl_fake.set(|s| (s.short, s.cut) = (false, true));
    assert!(disconnected(cl.write_frame(&light)));
}

/// The service, as far as the driver sees it (`devices/worker.rs`).
struct Service {
    fake: Fake,
    device: Option<FlexFans<Fake>>,
    exit: Option<f32>,
    failed: u32,
}

impl Service {
    /// Once a second.
    fn fans(&mut self, percent: f32) {
        if self.device.is_none()
            && let Ok(mut d) = self.fake.connect(0x0101)
        {
            self.failed = 0;
            match d.start() {
                Ok(()) => self.device = Some(d),
                Err(_) => _ = d.stop(),
            }
        }
        let Some(d) = &mut self.device else { return };
        let set = d.set_fan("fans", FanSet::Duty(percent));
        d.fan_readings();
        self.ends(set, 5);
    }
    fn light(&mut self, new: bool) {
        let Some(d) = &mut self.device else { return };
        let frame = vec![Rgb::new(1, 2, 3); d.total_leds()];
        let shown = if new {
            d.write_frame(&frame)
        } else {
            d.keepalive()
        };
        self.ends(shown, 20);
    }
    /// A session ends when the receiver is gone, or after `most` failures in a row.
    fn ends(&mut self, r: DeviceResult<()>, most: u32) {
        self.failed = match r {
            Ok(()) | Err(DeviceError::Unsupported(_)) => 0,
            Err(DeviceError::Disconnected) => most,
            Err(_) => self.failed + 1,
        };
        if self.failed >= most {
            self.end();
        }
    }
    fn end(&mut self) {
        if let Some(mut d) = self.device.take() {
            let_go(&mut d, self.exit);
        }
    }
}

/// Faults of every kind, fans added and taken away, the radio coming and going, in any
/// order: only duties these fans may get, nothing but one full speed beside the radio,
/// and full speed once that is wanted and the faults are over.
#[test]
fn whatever_goes_wrong_the_fans_stay_safe() {
    let mut x = 0x9E37_79B9_7F4A_7C15_u64;
    let mut random = |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    for _ in 0..4000 {
        let fake = Fake::new(status(1 + random(4) as u8, 53));
        fake.reach.elsewhere(false);
        let mut fans = Service {
            exit: [Some(100.0), Some(40.0), None][random(3) as usize],
            device: None,
            failed: 0,
            fake: fake.clone(),
        };
        let (mut radio, mut raised, mut log) = (false, false, Vec::new());
        for _ in 0..random(40) {
            let (step, on) = (random(14), random(2) == 0);
            let percent = random(101) as f32;
            log.push((step, on, percent));
            match step {
                0 => fake.set(|s| s.lost = on),
                1 => fake.set(|s| {
                    s.mute = [&[0x12][..], &[0x13], &[0x12, 0x13]][percent as usize % 3].into()
                }),
                2 => fake.set(|s| s.mute.clear()),
                3 => fake.set(|s| s.verdict = u8::from(on)),
                4 => fake.set(|s| s.broken = percent as u32 / 5),
                5 => fake.set(|s| s.status = status(1 + percent as u8 % 4, 53)),
                // (Another receiver isn't odd at an opening.)
                6 => fake.set(|s| s.status = odd()[1 + percent as usize % 5].clone()),
                7 if on => fake.reach.driven(ADDRESS, Instant::now()),
                7 => fake.reach.stopped(&ADDRESS),
                8 => fans.end(),
                9 | 10 => fans.light(on),
                _ => fans.fans(percent),
            }
            if step == 7 {
                (radio, raised) = (on, false);
            }
            let s = fake.state.lock().unwrap();
            assert!(s.wrong.is_empty(), "{:?} after {log:?}", s.wrong);
            // (A new device has to ask who it is.)
            for m in fake.take().iter().filter(|m| radio && m[0] != 0x12) {
                assert_eq!(m[..2], [0x13, 255], "beside the radio after {log:?}");
                assert!(!raised, "twice after {log:?}");
                raised = s.verdict == 0 && !s.mute.contains(&0x13);
            }
        }
        // The PC gets hot. A receiver that is odd and not open is only told if it was
        // slow by cable.
        fake.reach.stopped(&ADDRESS);
        fake.set(|s| (s.lost, s.verdict, s.broken, s.mute) = (false, 0, 0, vec![]));
        let odd = fans_of(&fake.state.lock().unwrap().status).is_none();
        let open = fans.device.is_some();
        for _ in 0..3 {
            if let Some(d) = &mut fans.device {
                // Its five seconds are over.
                d.read_again = None;
            }
            fans.fans(100.0);
            fans.light(false);
        }
        let s = fake.state.lock().unwrap();
        assert!(s.wrong.is_empty(), "{:?} after {log:?}", s.wrong);
        if open || !odd {
            let hot = &s.runs[..s.told];
            assert!(hot.iter().all(|&d| d == 255), "{hot:?} after {log:?}");
        }
        assert!(
            fake.reach.slow(&ADDRESS).is_none(),
            "still slow after {log:?}"
        );
    }
}

#[test]
fn the_notes_are_short() {
    for (pid, code, _, _) in EVERY {
        let mut reply = status(2, code);
        reply[29] |= 0x40;
        let d = Fake::new(reply).connect(pid).unwrap();
        let notes = d.capabilities().notes;
        assert!(notes.iter().all(|n| n.len() < 110), "{notes:?}");
        // Since the third check: the lighting notes only where colours go by cable, and
        // the one untried public driver of fan speed on `0103`, `0106` and `0107`.
        let streams = model(pid).streams;
        let says = |what: &str| notes.iter().any(|n| n.contains(what));
        assert!(!says("motherboard"), "a warning now: {pid:04x}");
        assert_eq!(d.warning().is_some(), streams, "{pid:04x}");
        assert!(!says("dimmed"), "the SL FLEX gets no colours by cable");
        assert_eq!(says("No colours by cable"), !streams, "{pid:04x}");
        assert_eq!(says("nobody reports"), matches!(pid, 0x0103 | 0x0106 | 0x0107));
    }
    assert_eq!(Status::parse(&golden_status()).unwrap().address, ADDRESS);
}

use super::*;
use crate::hid_util::MockIo;

/// Turns "05 01 09 04" into bytes.
fn hex(text: &str) -> Vec<u8> {
    text.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}

/// A stick: two 16-bit axes, one hat of eight positions from 0 on with its null state, four
/// bits of nothing, and twelve buttons with four bits of nothing after them. No report id.
const STICK: &str = "05 01 09 04 A1 01 \
    09 30 09 31 15 00 26 FF 7F 75 10 95 02 81 02 \
    09 39 15 00 25 07 75 04 95 01 81 42 75 04 95 01 81 03 \
    05 09 19 01 29 0C 15 00 25 01 75 01 95 0C 81 02 75 04 95 01 81 03 C0";

/// A gamepad with report ids: report 1 has the D-pad as four bits and ten buttons, report 2
/// a battery; a hat that counts from 1 on.
const GAMEPAD: &str = "05 01 09 05 A1 01 \
    85 01 09 90 09 91 09 92 09 93 15 00 25 01 75 01 95 04 81 02 \
    05 09 19 01 29 0A 75 01 95 0A 81 02 75 02 95 01 81 03 \
    85 02 05 06 09 20 26 FF 00 75 08 95 01 81 02 C0";

/// Two controllers of one device, as Linux shows them: a stick with three buttons and
/// another with two, each with a report of its own.
const TWO: &str = "05 01 09 04 A1 01 85 01 05 09 19 01 29 03 15 00 25 01 75 01 95 03 81 02 75 05 95 01 81 03 C0 \
    05 01 09 04 A1 01 85 02 05 09 19 01 29 02 75 01 95 02 81 02 75 06 95 01 81 03 C0";

fn layout(desc: &str, part: usize) -> Layout {
    Layout::of(&descriptor::parse(&hex(desc)).unwrap(), part)
}

fn names(keys: &[HeardKey]) -> Vec<&'static str> {
    keys.iter().map(|k| k.name()).collect()
}

/// What is down in a report, by name.
fn down(layout: &Layout, report: &str) -> Vec<&'static str> {
    let mut out = Vec::new();
    layout.read(&hex(report), &mut |s| {
        if let Said::Down(key, true) = s {
            out.push(key.name());
        }
    });
    out
}

#[test]
fn a_stick_tells_its_buttons_and_its_hat() {
    let stick = layout(STICK, 0);
    let mut all: Vec<String> = (1..=12).map(|n| format!("Button{n}")).collect();
    all.extend(["Hat1Up", "Hat1Right", "Hat1Down", "Hat1Left"].map(String::from));
    assert_eq!(names(&stick.keys), all);
    // The axes in the middle, the hat at rest (15), nothing down.
    assert!(down(&stick, "00 40 00 40 0F 00 00").is_empty());
    assert_eq!(down(&stick, "FF 7F FF 7F 0F 01 08"), ["Button1", "Button12"]);
    // The bits behind the last button are nothing.
    assert!(down(&stick, "00 00 00 00 0F 00 F0").is_empty());
    for (at, ways) in [
        ("00", &["Hat1Up"][..]),
        ("01", &["Hat1Up", "Hat1Right"]),
        ("02", &["Hat1Right"]),
        ("03", &["Hat1Right", "Hat1Down"]),
        ("04", &["Hat1Down"]),
        ("05", &["Hat1Down", "Hat1Left"]),
        ("06", &["Hat1Left"]),
        ("07", &["Hat1Up", "Hat1Left"]),
        ("08", &[]),
    ] {
        assert_eq!(down(&stick, &format!("00 40 00 40 {at} 00 00")), ways, "{at}");
    }
    // Cut short, it says what is there and nothing of the rest.
    assert_eq!(down(&stick, "00 40 00 40 02 01"), ["Button1", "Hat1Right"]);
    assert!(down(&stick, "").is_empty());
}

#[test]
fn a_hat_may_count_from_one_and_have_four_positions() {
    let hat = |first, positions| Hat { place: Place { report: 0, offset: 0, size: 4 }, first, positions, keys: hat_keys(1).unwrap() };
    let up = [true, false, false, false];
    assert_eq!((hat(1, 8).ways(0), hat(1, 8).ways(1), hat(1, 8).ways(9)), ([false; 4], up, [false; 4]));
    assert_eq!([0, 1, 2, 3].map(|v| hat(0, 4).ways(v).iter().position(|w| *w)), [Some(0), Some(1), Some(2), Some(3)]);
    assert!((0..4).all(|v| hat(0, 4).ways(v).iter().filter(|w| **w).count() == 1), "no corners");
}

#[test]
fn a_gamepads_reports_have_numbers_and_its_pad_is_a_hat() {
    let pad = layout(GAMEPAD, 0);
    assert!(pad.numbered);
    assert_eq!(pad.keys.len(), 14);
    // Up and right on the pad, button 10.
    assert_eq!(down(&pad, "01 05 20"), ["Button10", "Hat1Up", "Hat1Right"]);
    assert!(down(&pad, "02 FF FF").is_empty(), "the battery is no button");
}

#[test]
fn each_controller_of_a_device_has_its_own_buttons() {
    let (first, second) = (layout(TWO, 0), layout(TWO, 1));
    assert_eq!((first.keys.len(), second.keys.len()), (3, 2));
    assert_eq!((down(&first, "01 07"), down(&first, "02 03")), (vec!["Button1", "Button2", "Button3"], vec![]));
    assert_eq!(down(&second, "02 03"), ["Button1", "Button2"]);
    // Windows gives each a descriptor of its own: the second one's has only that one.
    let own = &TWO[TWO.find("C0").unwrap() + 3..];
    assert_eq!(layout(own, 1).keys.len(), 2);
    // A keyboard's keys are none, and neither is a mouse's button.
    let keyboard = "05 01 09 06 A1 01 05 07 19 E0 29 E7 15 00 25 01 75 01 95 08 81 02 C0";
    let mouse = "05 01 09 02 A1 01 05 09 19 01 29 05 15 00 25 01 75 01 95 05 81 02 75 03 95 01 81 03 C0";
    assert!(layout(keyboard, 0).keys.is_empty() && layout(mouse, 0).keys.is_empty());
}

fn listed(path: &str, (vid, pid): (u16, u16), serial: &str, product: &str, usage: u16, device: &str) -> Listed {
    Listed {
        vid,
        pid,
        serial: (!serial.is_empty()).then(|| serial.into()),
        product: product.into(),
        page: DESKTOP,
        usage,
        path: CString::new(path).unwrap(),
        device: device.into(),
        known: false,
    }
}

#[test]
fn the_controllers_plugged_in_are_found_and_told_apart() {
    let virpil = (0x3344, 0x0194);
    let mut all = vec![
        listed("b2", virpil, "L1", "LEFT VPC Stick", 0x04, "left"),
        listed("b1", virpil, "L1", "LEFT VPC Stick", 0x04, "left"),
        listed("c1", virpil, "R1", "RIGHT VPC Stick", 0x04, "right"),
        listed("p", (0x044F, 0xB68F), "", "", 0x08, "pedals"),
        // Candela knows this keyboard; it is a gamepad besides.
        listed("k1", (0x3434, 0x0E60), "", "Keychron Q6 HE 8K", 0x06, "keyboard"),
        listed("k2", (0x3434, 0x0E60), "", "Keychron Q6 HE 8K", 0x05, "keyboard"),
        // And this gamepad can type; Candela has no driver for it.
        listed("g1", (0x2DC8, 0x3106), "", "Pad", 0x05, "pad"),
        listed("g2", (0x2DC8, 0x3106), "", "Pad", 0x06, "pad"),
        listed("m", (0x046D, 0xC547), "", "Mouse", 0x02, "mouse"),
    ];
    all[4].known = true;
    let now = found(&all, &[]);
    let mut shown: Vec<(&str, &str)> = now.iter().map(|c| (c.name.as_str(), c.kind.id())).collect();
    shown.sort_unstable();
    assert_eq!(
        shown,
        [("LEFT VPC Stick", "stick"), ("LEFT VPC Stick (2)", "stick"), ("Pad", "gamepad"), ("RIGHT VPC Stick", "stick"), ("USB 044F:B68F", "controller")]
    );
    // Its paths number them, whatever order they are listed in.
    let of = |name: &str| now.iter().find(|c| c.name == name).unwrap();
    assert_eq!(of("LEFT VPC Stick").path.to_str(), Ok("b1"));
    let tags: BTreeSet<DeviceTag> = now.iter().map(|c| c.tag).collect();
    assert_eq!(tags.len(), 5, "each has its own");
    // The next look keeps those that are still there, with what is known of their buttons.
    all.swap(0, 1);
    all.retain(|l| l.device != "right");
    let next = found(&all, &now);
    assert_eq!(next.len(), 4);
    assert!(next.iter().all(|c| now.iter().any(|before| Arc::ptr_eq(before, c))));
    // Plugged in elsewhere, it is the same to the user, but opened anew.
    all[0].path = CString::new("b7").unwrap();
    all[1].path = CString::new("b8").unwrap();
    let moved = found(&all, &next);
    let there = moved.iter().find(|c| c.name == "LEFT VPC Stick").unwrap();
    assert!(there.tag == of("LEFT VPC Stick").tag && !Arc::ptr_eq(there, of("LEFT VPC Stick")));
}

/// Hears `reports`, each so many milliseconds after opening (the time changes nothing); what
/// was pressed (`+`) and let go.
fn heard(reports: &dyn Reports, sent: &[(u64, &str)]) -> Vec<String> {
    let mut hearer = Hearer::new(reports);
    let mut out = Vec::new();
    let mut tell = |key: HeardKey, down: bool| out.push(format!("{}{}", if down { '+' } else { '-' }, key.name()));
    for (_, report) in sent {
        hearer.take(&hex(report), &mut tell);
    }
    hearer.release(&mut tell);
    out
}

#[test]
fn what_is_down_when_it_is_opened_is_no_press() {
    let stick = layout(STICK, 0);
    // A switch that is on, and a stick that reports all the time.
    let on = "00 40 00 40 0F 04 00";
    assert_eq!(heard(&stick, &[(2, on), (3, on), (900, "00 40 00 40 0F 05 00"), (950, on)]), ["+Button1", "-Button1", "-Button3"]);
    // Switched off and on again, it is one.
    assert_eq!(heard(&stick, &[(2, on), (500, "00 40 00 40 0F 00 00"), (600, on)]), ["-Button3", "+Button3", "-Button3"]);
    // One that reports only changes, a switch on since it was opened: its first report,
    // when an axis moves, is how it stands, no press.
    assert_eq!(heard(&stick, &[(1500, "00 40 00 40 0F 01 00"), (1600, "00 40 00 40 0F 00 00")]), ["-Button1"]);
    // With several down it can't be told which it was.
    assert_eq!(heard(&stick, &[(1500, "00 40 00 40 0F 05 00"), (1600, "00 40 00 40 0F 04 00")]), ["-Button1", "-Button3"]);
}

#[test]
fn a_press_that_came_and_went_between_two_looks_is_heard() {
    let io = MockIo::new();
    let stick = layout(STICK, 0);
    for report in ["00 40 00 40 0F 00 00", "00 40 00 40 0F 02 00", "00 40 00 40 0F 00 00", "00 40 00 40 02 00 00"] {
        io.push_reply(hex(report));
    }
    let stop = AtomicBool::new(false);
    let mut out = Vec::new();
    let mut open = Open { io: io.clone(), reports: &stick };
    open.listen(&stop, &mut |key, down| {
        out.push((key.name(), down));
        // The hat is the last of them; what is down then is let go of.
        stop.store(key.name() == "Hat1Right", Ordering::Relaxed);
    })
    .unwrap();
    assert_eq!(out, [("Button2", true), ("Button2", false), ("Hat1Right", true), ("Hat1Right", false)]);
    assert!(io.log.lock().unwrap().writes.is_empty(), "nothing is ever sent");
}

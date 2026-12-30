//! The headsets' own settings, from `docs/protocols/logitech-headsets.md` (section
//! numbers in this file are that description's): its golden packets (section 13)
//! byte for byte, its section 11 row by row, the feature versions it names, and a
//! headset that goes off and comes back behind its receiver.

use super::*;
use crate::logitech_hidpp::audio::SETTLE;
use crate::logitech_hidpp::{NOTE_RULE, RULE_NO_SETTINGS, own_ids};
use crate::logitech_interface::{self, Interface, fixtures};
use candela_core::OPTION_GROUP_AUDIO;
use serde_json::{Value, json};

/// Section 6 of `logitech-headsets.md`, read on its own: whether `m` is one of its
/// requests. `at` names the feature at each (device, index), `versions` its
/// version.
pub(super) fn in_section_6(
    m: &[u8],
    at: &HashMap<(u8, u8), u16>,
    versions: &HashMap<(u8, u8), u8>,
) -> bool {
    if m.len() != 20 || m[0] != 0x11 || m[1] != 0xFF || m[3] & 0x0F != 0x0C {
        return false;
    }
    let zero = |from: usize| m[from..].iter().all(|&b| b == 0);
    let function = m[3] >> 4;
    if m[2] == 0x00 {
        // Find a feature.
        return function == 0 && zero(6);
    }
    let (Some(&number), Some(&version)) = (at.get(&(0xFF, m[2])), versions.get(&(0xFF, m[2])))
    else {
        return false;
    };
    match (number, function) {
        // Sidetone: read; set 0x00 to 0x64.
        (0x8300, 0) => zero(4),
        (0x8300, 1) => m[4] <= 0x64 && zero(5),
        // Equaliser: information, frequencies, gains (01 from version 1 on, 00 on
        // version 0).
        (0x8310, 0) => zero(4),
        (0x8310, 1) => zero(5),
        (0x8310, 2) => m[4] == u8::from(version >= 1) && zero(5),
        // Voltage, the timer's read and set.
        (0x1F20, 0 | 1) => zero(4),
        (0x1F20, 2) => zero(5),
        _ => false,
    }
}

/// Section 11 of `logitech-headsets.md`, read on its own: whether `m` is one of its
/// forbidden requests (the rows `logitech-hidpp.md` shares are read there).
pub(super) fn in_section_11(
    m: &[u8],
    at: &HashMap<(u8, u8), u16>,
    versions: &HashMap<(u8, u8), u8>,
) -> bool {
    // Any message to a Centurion headset.
    if matches!(m.first(), Some(0x50 | 0x51)) {
        return true;
    }
    if m.len() != 20 || m[0] != 0x11 {
        return false;
    }
    let Some(&number) = at.get(&(m[1], m[2])) else {
        return false;
    };
    let version = versions.get(&(m[1], m[2])).copied();
    match (number, m[3] >> 4) {
        // Equaliser writes (any persistence), noise reduction, sidetone mute.
        (0x8310, 3 | 5) | (0x8300, 3) => true,
        // The timer's write below version 2.
        (0x1F20, 2) => version.is_some_and(|v| v < 2),
        // Every other function of the three features.
        (0x8300, f) => f > 1,
        (0x8310, f) => f > 2,
        (0x1F20, f) => f > 2,
        // G keys, 0x8320, firmware update, reset and hidden features, the cookie.
        (0x8010 | 0x8320, _) => true,
        (0x00C0..=0x00C3 | 0x00D0 | 0x1802 | 0x1E00 | 0x1806 | 0x1800 | 0x1805 | 0x0020, _) => true,
        _ => false,
    }
}

/// The G733's audio features, as section 2's dump lists them (feature, index,
/// version).
const G733: [(u16, u8, u8); 3] = [(0x1F20, 8, 4), (0x8300, 7, 0), (0x8310, 6, 1)];
/// The PRO X Wireless's.
const PRO_X_WIRELESS: [(u16, u8, u8); 3] = [(0x1F20, 6, 4), (0x8300, 5, 0), (0x8310, 4, 1)];

fn headset_meta(pid: u16, name: &'static str) -> Meta {
    Meta {
        headset: true,
        ..meta(pid, name)
    }
}

/// The lookups of section 7 ("Open", steps 2 and 3): those of every device, then
/// 0x8300 and 0x8310 (golden packets 1, 2 and 4; 0x1F20 is packet 3), answered
/// from `found` (feature, index, version).
fn headset_lookups(t: &mut Talk, found: &[(u16, u8, u8)]) {
    t.headset = true;
    t.lookups(0xFF, found);
    for number in [0x8300u16, 0x8310] {
        let (index, version) = found
            .iter()
            .find(|f| f.0 == number)
            .map_or((0, 0), |f| (f.1, f.2));
        t.ask(
            &format!("11 FF 00 0C {:02X} {:02X}", number >> 8, number & 0xFF),
            &format!("11 FF 00 0C {index:02X} 00 {version:02X}"),
        );
        if index != 0 {
            t.at.insert((0xFF, index), number);
            t.versions.insert((0xFF, index), version);
        }
    }
}

/// Golden packets 8 to 11 with the equaliser at `index`: ten bands from 32 Hz to
/// 16 kHz with gains +3, +2, 0, 0, −1, −1, 0, +2, +4, +4 dB; `location` is the gains
/// read's byte (01 from version 1 on, 00 on version 0).
fn equaliser(t: &mut Talk, index: u8, location: u8) {
    let i = index;
    t.ask(
        &format!("11 FF {i:02X} 0C"),
        &format!("11 FF {i:02X} 0C 0A 0C 01 00 00"),
    );
    t.ask(
        &format!("11 FF {i:02X} 1C 00"),
        &format!("11 FF {i:02X} 1C 00 00 20 00 40 00 7D 00 FA 01 F4 03 E8 07 D0 00"),
    );
    t.ask(
        &format!("11 FF {i:02X} 1C 07"),
        &format!("11 FF {i:02X} 1C 07 0F A0 1F 40 3E 80"),
    );
    t.ask(
        &format!("11 FF {i:02X} 2C {location:02X}"),
        &format!("11 FF {i:02X} 2C 03 02 00 00 FF FF 00 02 04 04"),
    );
}

/// The settings read of a G733: sidetone `level`, `minutes` of auto power-off, the
/// equaliser (golden packets 5, 12 and 8 to 11).
fn g733_reads(t: &mut Talk, level: u8, minutes: u8) {
    t.ask("11 FF 07 0C", &format!("11 FF 07 0C {level:02X}"));
    t.ask("11 FF 08 1C", &format!("11 FF 08 1C {minutes:02X}"));
    equaliser(t, 6, 1);
}

/// A G733 that is on (golden packet 14: 3950 mV, discharging) with sidetone
/// `level` and `minutes` of auto power-off. No name or lighting, to keep the script
/// short.
fn g733_with(t: &mut Talk, level: u8, minutes: u8) -> Logitech<Scripted> {
    ping(t, 0xFF, 0x5A);
    headset_lookups(t, &G733);
    t.ask("11 FF 08 0C", "11 FF 08 0C 0F 6E 01");
    g733_reads(t, level, minutes);
    let d = Logitech::corded(t.bus(Gate::headset()), headset_meta(0x0AB5, "G733")).unwrap();
    t.check();
    d
}

/// The G733 of golden packets 5 and 12: sidetone 60, 30 minutes.
fn g733(t: &mut Talk) -> Logitech<Scripted> {
    g733_with(t, 0x3C, 0x1E)
}

/// The settings read of a PRO X Wireless: sidetone 80, 10 minutes, the equaliser.
fn pro_x_wireless_reads(t: &mut Talk) {
    t.ask("11 FF 05 0C", "11 FF 05 0C 50");
    t.ask("11 FF 06 1C", "11 FF 06 1C 0A");
    equaliser(t, 4, 1);
}

/// A PRO X Wireless that is on (golden packet 16's 4067 mV).
fn pro_x_wireless(t: &mut Talk) -> Logitech<Scripted> {
    ping(t, 0xFF, 0x5A);
    headset_lookups(t, &PRO_X_WIRELESS);
    t.ask("11 FF 06 0C", "11 FF 06 0C 0F E3 01");
    pro_x_wireless_reads(t);
    let meta = headset_meta(0x0ABA, "PRO X Wireless");
    let d = Logitech::corded(t.bus(Gate::headset()), meta).unwrap();
    t.check();
    d
}

/// A headset's gate that learned `features` as root lookups teach it.
fn gate_with(features: &[(u16, u8, u8)]) -> Gate {
    let mut gate = Gate::headset();
    for &(number, index, version) in features {
        gate.learn(0xFF, index, number);
        gate.learn_version(0xFF, index, version);
    }
    gate
}

/// Option `key`'s value.
fn value<I: HidIo>(d: &Logitech<I>, key: &str) -> Value {
    d.options()
        .into_iter()
        .find(|o| o.key == key)
        .map(|o| o.value)
        .unwrap_or_else(|| panic!("no option {key}"))
}

fn keys<I: HidIo>(d: &Logitech<I>) -> Vec<String> {
    d.options().into_iter().map(|o| o.key).collect()
}

fn is_off<I: HidIo>(d: &Logitech<I>) -> bool {
    matches!(d.members[0].link, Link::Off { .. })
}

/// One keepalive with nothing else waiting.
fn tick(t: &mut Talk, d: &mut Logitech<Scripted>) {
    t.quiet();
    d.keepalive().unwrap();
    t.check();
}

/// A headset a device rule opened (its own ids aren't the entry's) reads what its
/// model's open reads, and gets none of its settings: none offered, every set
/// refused and nothing written, and a note that says so.
#[test]
fn a_headset_a_rule_opened_gets_no_settings() {
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    headset_lookups(&mut t, &G733);
    t.ask("11 FF 08 0C", "11 FF 08 0C 0F 6E 01");
    g733_reads(&mut t, 0x3C, 0x1E);
    let meta = Meta {
        settings: false,
        ..headset_meta(0x0AB5, "G733")
    };
    let mut d = Logitech::corded(t.bus(Gate::headset()), meta).unwrap();
    t.check();
    assert!(d.options().is_empty(), "{:?}", d.options());
    assert_eq!(d.open_notes, [NOTE_RULE]);
    d.start().unwrap();
    t.check();
    for (key, v) in [("sidetone", json!(40)), ("auto_off", json!("10 minutes"))] {
        let e = d.set_option(key, &v).unwrap_err().to_string();
        assert!(e.contains(RULE_NO_SETTINGS), "{key}: {e}");
    }
    wait(&d, 1000);
    tick(&mut t, &mut d);
    // Its own model's open offers them.
    let mut t = Talk::default();
    assert!(!keys(&g733(&mut t)).is_empty());
    // Which ids are a device's own.
    for e in SUPPORTED.iter().filter(|e| super::super::is_headset(e)) {
        let pid = e.pid.unwrap();
        assert!(own_ids(e.vid, pid, e), "{}", e.name);
        assert!(!own_ids(e.vid, pid ^ 0x0001, e), "{}", e.name);
        assert!(!own_ids(0x1234, 0x5678, e), "{}", e.name);
    }
}

#[test]
fn the_new_headsets_are_listed_under_rule_h() {
    for pid in [
        0x0A66, 0x0AC4, 0x0AA7, 0x0AAA, 0x0ABA, 0x0A9B, 0x0A9C, 0x0A6D,
    ] {
        let e = SUPPORTED.iter().find(|e| e.pid == Some(pid)).unwrap();
        assert!(super::super::is_headset(e), "{pid:04x}");
    }
    // Section 2's Centurion and out-of-scope headsets aren't.
    for pid in [
        0x0AF7, 0x0B18, 0x0B19, 0x0B45, 0x0B35, 0x0B2E, 0x0B34, 0x0B21, 0x0B39, 0x0A1F, 0x0ACB,
        0x0B1C, 0x0AAD, 0x0ADE,
        // The Yeti GX microphone, and an unknown id (section 16).
        0x0AFC, 0x0AFB,
    ] {
        assert!(SUPPORTED.iter().all(|e| e.pid != Some(pid)), "{pid:04x}");
    }
}

#[test]
fn section_2_a_centurion_interface_gets_no_hidpp_even_under_a_listed_id() {
    // A listed id decides nothing: only after the check.
    let centurion = Interface::read(&fixtures::centurion_interface(0x51), &[]).unwrap();
    assert!(logitech_interface::hidpp_headset(&centurion).is_err());
    let both = [fixtures::hidpp_interface(), fixtures::centurion(0x50)].concat();
    let both = Interface::read(&both, &[]).unwrap();
    assert!(logitech_interface::hidpp_headset(&both).is_err());
    let hidpp = Interface::read(&fixtures::hidpp_interface(), &[]).unwrap();
    assert!(logitech_interface::hidpp_headset(&hidpp).is_ok());
}

#[test]
fn golden_packets_1_2_3_14_5_12_and_8_to_11_open_a_g733() {
    let mut t = Talk::default();
    let d = g733(&mut t);
    assert_eq!(d.info().kind, DeviceKind::Headset);
    assert_eq!(keys(&d), ["sidetone", "auto_off"]);
    for o in d.options() {
        assert_eq!(o.group.as_deref(), Some(OPTION_GROUP_AUDIO));
        assert!(o.on_device, "{}", o.key);
    }
    assert_eq!(value(&d, "sidetone"), json!(60));
    assert_eq!(value(&d, "auto_off"), json!("30 minutes"));
    let choices = d
        .options()
        .into_iter()
        .find(|o| o.key == "auto_off")
        .unwrap();
    assert_eq!(
        choices.kind,
        candela_core::OptionKind::Choice {
            options: [
                "Never",
                "1 minute",
                "2 minutes",
                "5 minutes",
                "10 minutes",
                "15 minutes",
                "30 minutes",
            ]
            .map(String::from)
            .to_vec()
        }
    );
    // Packet 14: 3950 mV, valid, not charging.
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: protocol::percent_from_millivolts(3950),
            charging: false
        })
    );
    // Packets 8 to 11: ten bands, gains at offset 4 (open question 11).
    let eq = d.members[0].audio.as_ref().unwrap().equaliser().unwrap();
    assert!(!eq.stored);
    assert_eq!(
        eq.bands,
        [
            (32, 3),
            (64, 2),
            (125, 0),
            (250, 0),
            (500, -1),
            (1000, -1),
            (2000, 0),
            (4000, 2),
            (8000, 4),
            (16000, 4)
        ]
    );
    assert!(noted(
        &d,
        "G733: equaliser in use, read only (Candela doesn't change it): 32 Hz +3 dB, 64 Hz +2 dB, \
         125 Hz 0 dB, 250 Hz 0 dB, 500 Hz -1 dB, 1 kHz -1 dB, 2 kHz 0 dB, 4 kHz +2 dB, 8 kHz \
         +4 dB, 16 kHz +4 dB."
    ));
}

#[test]
fn golden_packet_4_a_g535_shows_no_equaliser_and_no_timer_on_version_0() {
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    // Section 2's G535: 0x8300 version 0 at 4, 0x1F20 version 0 at 5, no 0x8310.
    headset_lookups(&mut t, &[(0x1F20, 5, 0), (0x8300, 4, 0)]);
    t.ask("11 FF 05 0C", "11 FF 05 0C 0F 6E 01");
    t.ask("11 FF 04 0C", "11 FF 04 0C 32");
    let d = Logitech::corded(t.bus(Gate::headset()), headset_meta(0x0AC4, "G535")).unwrap();
    t.check();
    assert_eq!(keys(&d), ["sidetone"]);
    assert_eq!(value(&d, "sidetone"), json!(50));
    assert!(!noted(&d, "equaliser"));
}

#[test]
fn a_reset_puts_each_models_own_auto_power_off_back() {
    // The G733 is known under both its receivers' ids.
    let g733 = SUPPORTED.iter().find(|e| e.pid == Some(0x0AB6)).unwrap();
    assert!(super::super::is_headset(g733));
    for (pid, reset) in [(0x0AB5, "30 minutes"), (0x0A5B, "15 minutes"), (0x0A87, "15 minutes"), (0x0A66, "5 minutes")] {
        let mut t = Talk::default();
        ping(&mut t, 0xFF, 0x5A);
        headset_lookups(&mut t, &G733);
        t.ask("11 FF 08 0C", "11 FF 08 0C 0F 6E 01");
        g733_reads(&mut t, 60, 10);
        let d = Logitech::corded(t.bus(Gate::headset()), headset_meta(pid, "Headset")).unwrap();
        let auto_off = d.options().into_iter().find(|o| o.key == "auto_off").unwrap();
        assert_eq!(auto_off.default, json!(reset), "{pid:04x}");
    }
}

#[test]
fn golden_packet_6_sidetone_goes_out_once_after_half_a_second() {
    assert_eq!(SETTLE, ms(500));
    let mut t = Talk::default();
    let mut d = g733(&mut t);
    d.start().unwrap();
    t.check();
    d.set_option("sidetone", &json!(40)).unwrap();
    wait(&d, 300);
    d.set_option("sidetone", &json!(25)).unwrap();
    // The user's value shows at once.
    assert_eq!(value(&d, "sidetone"), json!(25));
    // Nothing until the last change has stood for half a second.
    wait(&d, 499);
    tick(&mut t, &mut d);
    wait(&d, 1);
    t.echo("11 FF 07 1C 19");
    tick(&mut t, &mut d);
    assert_eq!(d.members[0].audio.as_ref().unwrap().level(), Some(25));
    // Once.
    wait(&d, 5000);
    tick(&mut t, &mut d);
}

#[test]
fn golden_packet_13_the_auto_power_off_goes_out_as_chosen() {
    let mut t = Talk::default();
    let mut d = g733(&mut t);
    d.start().unwrap();
    d.set_option("auto_off", &json!("10 minutes")).unwrap();
    wait(&d, 500);
    t.echo("11 FF 08 2C 0A");
    tick(&mut t, &mut d);
    assert_eq!(value(&d, "auto_off"), json!("10 minutes"));
    // A frame times the change as a keepalive does.
    d.set_option("auto_off", &json!("Never")).unwrap();
    wait(&d, 500);
    t.echo("11 FF 08 2C 00");
    d.write_frame(&[]).unwrap();
    t.check();
}

#[test]
fn golden_packets_7_15_and_16_a_change_while_the_headset_is_off_waits_for_it() {
    let mut t = Talk::default();
    let mut d = pro_x_wireless(&mut t);
    d.start().unwrap();
    assert_eq!(value(&d, "sidetone"), json!(80));
    d.set_option("sidetone", &json!(25)).unwrap();
    wait(&d, 500);
    // Packet 7: the receiver answers error 5: the headset is off.
    t.ask("11 FF 05 1C 19", "11 FF FF 05 1C 05");
    tick(&mut t, &mut d);
    assert!(is_off(&d));
    assert_eq!(d.battery(), None);
    assert_eq!(value(&d, "sidetone"), Value::Null);
    assert_eq!(value(&d, "auto_off"), Value::Null);
    assert!(noted(&d, "PRO X Wireless is off or out of range"));
    // Another change: the user is told, and it is kept for the headset.
    let e = d.set_option("sidetone", &json!(30)).unwrap_err();
    assert!(
        e.to_string()
            .contains("The headset is off or out of range: Candela sends this when it is back"),
        "{e}"
    );
    // Nothing goes to it while it is off; packet 15 changes nothing.
    wait(&d, 5000);
    tick(&mut t, &mut d);
    t.arrives("11 FF 06 00");
    tick(&mut t, &mut d);
    assert!(is_off(&d));
    // Packet 16: on again. Its features are looked up and its settings read again
    // (section 7, "Headset comes back"); nothing is sent on Candela's own.
    t.arrives("11 FF 06 00 0F E3 01");
    t.quiet();
    headset_lookups(&mut t, &PRO_X_WIRELESS);
    pro_x_wireless_reads(&mut t);
    d.keepalive().unwrap();
    t.check();
    assert_eq!(d.members[0].link, Link::Awake);
    assert_eq!(
        d.battery().map(|b| b.percent),
        Some(protocol::percent_from_millivolts(4067))
    );
    // The user's last change shows, and goes out.
    assert_eq!(value(&d, "sidetone"), json!(30));
    assert_eq!(value(&d, "auto_off"), json!("10 minutes"));
    t.echo("11 FF 05 1C 1E");
    tick(&mut t, &mut d);
    assert_eq!(d.members[0].audio.as_ref().unwrap().level(), Some(30));
}

#[test]
fn golden_packet_17_error_2_is_read_and_101_is_never_sent() {
    let req = h("11 FF 07 1C 65");
    assert_eq!(
        protocol::classify(&req, &h("11 FF FF 07 1C 02")),
        Incoming::Error2(2)
    );
    assert!(gate_with(&G733).check(&req).is_err());
    // The option's range stops it first: 101 becomes 100.
    let mut t = Talk::default();
    let mut d = g733(&mut t);
    d.start().unwrap();
    d.set_option("sidetone", &json!(101)).unwrap();
    wait(&d, 500);
    t.echo("11 FF 07 1C 64");
    tick(&mut t, &mut d);
}

#[test]
fn a_refused_change_isnt_sent_again_and_the_old_value_stays() {
    let mut t = Talk::default();
    let mut d = g733(&mut t);
    d.start().unwrap();
    d.set_option("sidetone", &json!(50)).unwrap();
    wait(&d, 500);
    // Section 5: error 2 is logged, not retried.
    t.ask("11 FF 07 1C 32", "11 FF FF 07 1C 02");
    tick(&mut t, &mut d);
    assert_eq!(value(&d, "sidetone"), json!(60));
    assert_eq!(d.members[0].link, Link::Awake);
    wait(&d, 5000);
    tick(&mut t, &mut d);
}

#[test]
fn a_change_without_an_answer_after_its_retry_marks_the_headset_off_until_it_reads_on() {
    let mut t = Talk::default();
    let mut d = g733(&mut t);
    d.start().unwrap();
    d.set_option("sidetone", &json!(50)).unwrap();
    wait(&d, 500);
    // Section 7: no reply, retried once, then off.
    t.unanswered("11 FF 07 1C 32");
    t.unanswered("11 FF 07 1C 32");
    tick(&mut t, &mut d);
    assert!(is_off(&d));
    // While off, 0x1F20 is read once a minute; error 5 keeps it off.
    wait(&d, 59_999);
    tick(&mut t, &mut d);
    wait(&d, 1);
    t.ask("11 FF 08 0C", "11 FF FF 08 0C 05");
    tick(&mut t, &mut d);
    assert!(is_off(&d));
    // A valid reading: on again. Looked up and read again; then the battery and the
    // change that waited.
    wait(&d, 60_000);
    t.ask("11 FF 08 0C", "11 FF 08 0C 0F 6E 01");
    headset_lookups(&mut t, &G733);
    g733_reads(&mut t, 0x3C, 0x1E);
    tick(&mut t, &mut d);
    assert_eq!(d.members[0].link, Link::Awake);
    t.ask("11 FF 08 0C", "11 FF 08 0C 0F 6E 01");
    t.echo("11 FF 07 1C 32");
    tick(&mut t, &mut d);
    assert_eq!(value(&d, "sidetone"), json!(50));
}

#[test]
fn a_change_while_candela_is_paused_waits_for_the_start() {
    let mut t = Talk::default();
    let mut d = g733(&mut t);
    let e = d.set_option("sidetone", &json!(25)).unwrap_err();
    assert!(e.to_string().contains("paused"), "{e}");
    assert!(noted(&d, "goes out when Candela drives the headset again"));
    assert_eq!(value(&d, "sidetone"), json!(25));
    d.start().unwrap();
    wait(&d, 500);
    t.echo("11 FF 07 1C 19");
    tick(&mut t, &mut d);
    // A change, then a stop before it stood for half a second: nothing goes out
    // at the stop, and it goes out after the next start.
    d.set_option("sidetone", &json!(30)).unwrap();
    d.stop().unwrap();
    t.check();
    d.start().unwrap();
    wait(&d, 500);
    t.echo("11 FF 07 1C 1E");
    tick(&mut t, &mut d);
}

#[test]
fn settings_follow_the_feature_versions_the_description_names() {
    // (0x8300, 0x1F20, 0x8310 versions) → the options, and the gains' location.
    type Case = ((u8, u8, u8), &'static [&'static str], Option<u8>);
    let cases: [Case; 4] = [
        ((0, 4, 1), &["sidetone", "auto_off"], Some(1)),
        ((1, 2, 0), &["sidetone", "auto_off"], Some(0)),
        ((0, 1, 2), &["sidetone"], Some(1)),
        ((2, 0, 3), &[], None),
    ];
    for ((sidetone, timer, eq), want, location) in cases {
        let mut t = Talk::default();
        ping(&mut t, 0xFF, 0x5A);
        headset_lookups(
            &mut t,
            &[(0x1F20, 8, timer), (0x8300, 7, sidetone), (0x8310, 6, eq)],
        );
        t.ask("11 FF 08 0C", "11 FF 08 0C 0F 6E 01");
        if sidetone <= 1 {
            t.ask("11 FF 07 0C", "11 FF 07 0C 3C");
        }
        if timer >= 2 {
            t.ask("11 FF 08 1C", "11 FF 08 1C 1E");
        }
        if let Some(l) = location {
            equaliser(&mut t, 6, l);
        }
        let d = Logitech::corded(t.bus(Gate::headset()), headset_meta(0x0AB5, "G733")).unwrap();
        t.check();
        assert_eq!(keys(&d), want, "versions {sidetone} {timer} {eq}");
        let stored = d.members[0]
            .audio
            .as_ref()
            .unwrap()
            .equaliser()
            .map(|e| e.stored);
        assert_eq!(stored, location.map(|l| l == 0));
        if location == Some(0) {
            assert!(noted(&d, "equaliser stored on the headset"));
        }
    }
}

#[test]
fn a_timer_outside_the_choices_shows_and_may_be_chosen_again() {
    let mut t = Talk::default();
    let mut d = g733_with(&mut t, 0x3C, 0x3C);
    assert_eq!(value(&d, "auto_off"), json!("60 minutes"));
    d.start().unwrap();
    d.set_option("auto_off", &json!("5 minutes")).unwrap();
    wait(&d, 500);
    t.echo("11 FF 08 2C 05");
    tick(&mut t, &mut d);
    // 60 isn't among section 1's choices any more once 5 is read... but the
    // headset said 60, so it stays a choice for this session.
    d.set_option("auto_off", &json!("60 minutes")).unwrap();
    wait(&d, 500);
    t.echo("11 FF 08 2C 3C");
    tick(&mut t, &mut d);
    // A value nobody read can't be chosen.
    assert!(d.set_option("auto_off", &json!("45 minutes")).is_err());
}

#[test]
fn the_g733_note_says_how_to_bring_its_sidetone_back() {
    let mut t = Talk::default();
    let d = g733(&mut t);
    assert!(noted(&d, "Move the Sidetone slider to bring it back"));
    let mut t = Talk::default();
    let d = pro_x_wireless(&mut t);
    assert!(!noted(&d, "Move the Sidetone slider"));
}

#[test]
fn a_sidetone_event_has_the_level_read_again() {
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    headset_lookups(&mut t, &[(0x1F20, 8, 4), (0x8300, 7, 1)]);
    t.ask("11 FF 08 0C", "11 FF 08 0C 0F 6E 01");
    t.ask("11 FF 07 0C", "11 FF 07 0C 3C");
    t.ask("11 FF 08 1C", "11 FF 08 1C 1E");
    let mut d = Logitech::corded(t.bus(Gate::headset()), headset_meta(0x0AB5, "G733")).unwrap();
    t.check();
    // Version 1's event 0: channel 1 changed to 50 on the headset (section 4.2).
    t.arrives("11 FF 07 00 01 32 00");
    tick(&mut t, &mut d);
    t.ask("11 FF 07 0C", "11 FF 07 0C 32");
    tick(&mut t, &mut d);
    assert_eq!(value(&d, "sidetone"), json!(50));
}

#[test]
fn refresh_reads_the_settings_again() {
    let mut t = Talk::default();
    let mut d = g733(&mut t);
    t.ask("11 FF 08 0C", "11 FF 08 0C 0F 6E 03");
    g733_reads(&mut t, 0x14, 0x0A);
    d.refresh().unwrap();
    t.check();
    assert_eq!(value(&d, "sidetone"), json!(20));
    assert_eq!(value(&d, "auto_off"), json!("10 minutes"));
    assert!(d.battery().is_some_and(|b| b.charging));
}

#[test]
fn a_headset_off_at_open_gets_null_settings_until_its_event() {
    let mut t = Talk::default();
    ping(&mut t, 0xFF, 0x5A);
    headset_lookups(&mut t, &G733);
    // Section 7, "Open", step 4: error 5, the headset is off.
    t.ask("11 FF 08 0C", "11 FF FF 08 0C 05");
    let mut d = Logitech::corded(t.bus(Gate::headset()), headset_meta(0x0AB5, "G733")).unwrap();
    t.check();
    assert!(is_off(&d));
    assert_eq!(d.info().name, "G733");
    assert_eq!(d.battery(), None);
    assert_eq!(keys(&d), ["sidetone", "auto_off"]);
    assert_eq!(value(&d, "sidetone"), Value::Null);
    assert!(noted(&d, "G733 was off when Candela opened it"));
    d.start().unwrap();
    t.check();
    // Its event: on (golden packet 16's layout at the G733's index).
    t.arrives("11 FF 08 00 0F 6E 01");
    t.quiet();
    headset_lookups(&mut t, &G733);
    g733_reads(&mut t, 0x3C, 0x1E);
    d.keepalive().unwrap();
    t.check();
    assert_eq!(d.members[0].link, Link::Awake);
    assert_eq!(value(&d, "sidetone"), json!(60));
    assert!(d.battery().is_some());
}

#[test]
fn a_headset_that_doesnt_answer_at_open_isnt_opened_and_index_1_isnt_tried() {
    let mut t = Talk {
        headset: true,
        ..Talk::default()
    };
    t.unanswered("11 FF 00 1C 00 00 5A");
    t.unanswered("11 FF 00 1C 00 00 5B");
    let e = Logitech::corded(
        t.bus(Gate::headset()),
        headset_meta(0x0ABA, "PRO X Wireless"),
    )
    .err()
    .unwrap();
    t.check();
    assert!(e.contains("Switch it on"), "{e}");
}

/// A headset with one 0x8070 zone at 9 besides 0x1F20 (version 4 at 8) and
/// sidetone (0x8300 at 7).
fn lit_headset(t: &mut Talk) -> Logitech<Scripted> {
    ping(t, 0xFF, 0x5A);
    headset_lookups(t, &[(0x1F20, 8, 4), (0x8070, 9, 0), (0x8300, 7, 0)]);
    t.ask("11 FF 08 0C", "11 FF 08 0C 0F 6E 01");
    t.ask("11 FF 09 0C", "11 FF 09 0C 01");
    steady_zone(t, 0xFF, 9, 0, 1);
    t.ask("11 FF 07 0C", "11 FF 07 0C 3C");
    t.ask("11 FF 08 1C", "11 FF 08 1C 1E");
    let d = Logitech::corded(t.bus(Gate::headset()), headset_meta(0x0AB5, "G733")).unwrap();
    t.check();
    d
}

fn lit_claim(t: &mut Talk) {
    t.ask("11 FF 09 7C", "11 FF 09 7C 00");
    t.echo("11 FF 09 8C 01 01");
}

#[test]
fn error_5_on_the_lighting_of_a_headset_that_went_off_is_off_not_a_lost_claim() {
    let mut t = Talk::default();
    let mut d = lit_headset(&mut t);
    lit_claim(&mut t);
    d.start().unwrap();
    t.check();
    // A colour answered with error 5; 0x1F20 says off too (section 5).
    t.ask("11 FF 09 3C 00 00 FF 00 00 02", "11 FF FF 09 3C 05");
    t.ask("11 FF 08 0C", "11 FF FF 08 0C 05");
    d.write_frame(&[RED]).unwrap();
    t.check();
    assert!(is_off(&d));
    assert_eq!(control(&d, 0), Control::Held);
    // Nothing goes out while it is off.
    d.write_frame(&[GREEN]).unwrap();
    t.check();
    // On again: looked up, read again, and the lighting taken again.
    t.arrives("11 FF 08 00 0F 6E 01");
    t.quiet();
    headset_lookups(&mut t, &[(0x1F20, 8, 4), (0x8070, 9, 0), (0x8300, 7, 0)]);
    t.ask("11 FF 07 0C", "11 FF 07 0C 3C");
    t.ask("11 FF 08 1C", "11 FF 08 1C 1E");
    lit_claim(&mut t);
    d.keepalive().unwrap();
    t.check();
    assert_eq!(d.members[0].link, Link::Awake);
    assert_eq!(control(&d, 0), Control::Held);
    t.echo("11 FF 09 3C 00 00 00 FF 00 02");
    d.write_frame(&[GREEN]).unwrap();
    t.check();
}

#[test]
fn error_5_on_the_lighting_of_a_headset_that_is_on_is_a_lost_claim() {
    let mut t = Talk::default();
    let mut d = lit_headset(&mut t);
    lit_claim(&mut t);
    d.start().unwrap();
    t.check();
    t.ask("11 FF 09 3C 00 00 FF 00 00 02", "11 FF FF 09 3C 05");
    t.ask("11 FF 08 0C", "11 FF 08 0C 0F 6E 01");
    // Taken again, as logitech-hidpp.md says for a lost claim.
    lit_claim(&mut t);
    d.write_frame(&[RED]).unwrap();
    t.check();
    assert_eq!(d.members[0].link, Link::Awake);
    assert_eq!(control(&d, 0), Control::Held);
}

#[test]
fn the_headset_gate_lets_out_only_the_audio_requests_of_section_6() {
    let gate = gate_with(&G733);
    let (mut at, mut versions) = (HashMap::new(), HashMap::new());
    for (number, index, version) in G733 {
        at.insert((0xFF, index), number);
        versions.insert((0xFF, index), version);
    }
    let mut passed = Vec::new();
    for index in [6u8, 7, 8] {
        for function in 0..16u8 {
            for p4 in [
                0x00u8, 0x01, 0x02, 0x05, 0x07, 0x0A, 0x0E, 0x0F, 0x1E, 0x3C, 0x64, 0x65, 0xC8,
                0xFF,
            ] {
                for p5 in [0x00u8, 0x01] {
                    let m = protocol::request(0xFF, index, function, &[p4, p5]);
                    if gate.check(&m).is_ok() {
                        assert!(in_section_6(&m, &at, &versions), "{}", hx(&m));
                        assert!(!in_section_11(&m, &at, &versions), "{}", hx(&m));
                        passed.push(hx(&m));
                    }
                }
            }
        }
    }
    let want: Vec<String> = [
        // 0x8310 version 1: information, frequencies from bands 0 to 14, active gains.
        "11 FF 06 0C",
        "11 FF 06 1C 00",
        "11 FF 06 1C 01",
        "11 FF 06 1C 02",
        "11 FF 06 1C 05",
        "11 FF 06 1C 07",
        "11 FF 06 1C 0A",
        "11 FF 06 1C 0E",
        "11 FF 06 2C 01",
        // 0x8300 version 0: read, set 0 to 100.
        "11 FF 07 0C",
        "11 FF 07 1C 00",
        "11 FF 07 1C 01",
        "11 FF 07 1C 02",
        "11 FF 07 1C 05",
        "11 FF 07 1C 07",
        "11 FF 07 1C 0A",
        "11 FF 07 1C 0E",
        "11 FF 07 1C 0F",
        "11 FF 07 1C 1E",
        "11 FF 07 1C 3C",
        "11 FF 07 1C 64",
        // 0x1F20 version 4: voltage, the timer's read, the timer set to a choice.
        "11 FF 08 0C",
        "11 FF 08 1C",
        "11 FF 08 2C 00",
        "11 FF 08 2C 01",
        "11 FF 08 2C 02",
        "11 FF 08 2C 05",
        "11 FF 08 2C 0A",
        "11 FF 08 2C 0F",
        "11 FF 08 2C 1E",
    ]
    .iter()
    .map(|s| hx(&h(s)))
    .collect();
    assert_eq!(passed, want);
    // Root lookups: what every device asks for, and the two audio features.
    for number in ASKED.iter().chain(&[0x8300, 0x8310]) {
        let m = protocol::find_feature(0xFF, *number);
        assert!(gate.check(&m).is_ok(), "{number:04x}");
    }
}

#[test]
fn only_a_headsets_gate_lets_audio_requests_out() {
    let mut gate = Gate::corded();
    for (number, index, version) in G733 {
        gate.learn(0xFF, index, number);
        gate.learn_version(0xFF, index, version);
    }
    for m in [
        "11 FF 00 0C 83 00",
        "11 FF 00 0C 83 10",
        "11 FF 07 0C",
        "11 FF 07 1C 19",
        "11 FF 06 0C",
        "11 FF 08 1C",
        "11 FF 08 2C 0A",
    ] {
        assert!(gate.check(&h(m)).is_err(), "{m}");
    }
    // Device index 1 is a corded device's, never a headset's.
    assert!(gate_with(&G733).check(&h("11 01 00 1C 00 00 5A")).is_err());
    assert!(gate_with(&G733).check(&h("11 01 07 0C")).is_err());
}

#[test]
fn the_versions_decide_what_the_gate_lets_out() {
    for (version, allowed) in [(0u8, false), (1, false), (2, true), (3, true), (4, true)] {
        let gate = gate_with(&[(0x1F20, 8, version)]);
        assert_eq!(gate.check(&h("11 FF 08 1C")).is_ok(), allowed, "{version}");
        assert_eq!(
            gate.check(&h("11 FF 08 2C 0A")).is_ok(),
            allowed,
            "{version}"
        );
        assert!(gate.check(&h("11 FF 08 0C")).is_ok());
    }
    for (version, allowed) in [(0u8, true), (1, true), (2, false)] {
        let gate = gate_with(&[(0x8300, 7, version)]);
        assert_eq!(gate.check(&h("11 FF 07 0C")).is_ok(), allowed, "{version}");
        assert_eq!(
            gate.check(&h("11 FF 07 1C 19")).is_ok(),
            allowed,
            "{version}"
        );
    }
    for (version, location) in [(0u8, Some(0u8)), (1, Some(1)), (2, Some(1)), (3, None)] {
        let gate = gate_with(&[(0x8310, 6, version)]);
        for l in [0u8, 1] {
            let m = h(&format!("11 FF 06 2C {l:02X}"));
            assert_eq!(gate.check(&m).is_ok(), location == Some(l), "{version} {l}");
        }
        assert_eq!(gate.check(&h("11 FF 06 0C")).is_ok(), location.is_some());
    }
}

#[test]
fn every_row_of_section_11_is_refused() {
    // The G733's features, and others a headset may list, as if Candela had
    // learned them: 0x8010 (G keys), 0x8320, 0x8100 and 0x8101 (onboard profiles),
    // firmware update, reset and hidden features, the cookie.
    let extra: [(u16, u8, u8); 16] = [
        (0x8300, 4, 0),
        (0x8010, 0x0A, 0),
        (0x8320, 0x0B, 0),
        (0x8100, 0x11, 0),
        (0x8101, 0x12, 0),
        (0x00C0, 0x13, 0),
        (0x00C1, 0x14, 0),
        (0x00C2, 0x15, 0),
        (0x00C3, 0x16, 0),
        (0x00D0, 0x17, 0),
        (0x1802, 0x18, 0),
        (0x1E00, 0x19, 0),
        (0x1806, 0x1A, 0),
        (0x1800, 0x1B, 0),
        (0x1805, 0x1C, 0),
        (0x0020, 0x1D, 0),
    ];
    let features: Vec<(u16, u8, u8)> = G733.iter().chain(&extra).copied().collect();
    let gate = gate_with(&features);
    let (mut at, mut versions) = (HashMap::new(), HashMap::new());
    for &(number, index, version) in &features {
        at.insert((0xFF, index), number);
        versions.insert((0xFF, index), version);
    }
    let rows: [(&str, &[&str]); 14] = [
        (
            "equaliser write saved to EEPROM",
            &[
                "11 FF 06 3C 01 00 00 00 00 00 00 00 00 00 00",
                "11 FF 06 3C 02 00 00 00 00 00 00 00 00 00 00",
            ],
        ),
        (
            "equaliser write to RAM only",
            &[
                "11 FF 06 3C 00 00 00 00 00 00 00 00 00 00 00",
                "11 FF 06 3C",
            ],
        ),
        (
            "microphone noise reduction write",
            &["11 FF 06 5C 01", "11 FF 06 5C"],
        ),
        ("sidetone mute write", &["11 FF 07 3C 01 01", "11 FF 07 3C"]),
        (
            "other functions of 0x8300, 0x8310 and 0x1F20",
            &[
                "11 FF 07 2C",
                "11 FF 07 4C",
                "11 FF 07 FC",
                "11 FF 06 4C",
                "11 FF 06 6C",
                "11 FF 06 FC",
                "11 FF 08 3C",
                "11 FF 08 FC",
            ],
        ),
        (
            "the G533's sidetone message",
            &[
                "11 FF 04 0C 00 00 00 00 00 C8",
                "11 FF 04 0C 01 02 03 04 05 FF",
            ],
        ),
        (
            "G-key settings",
            &["11 FF 0A 0C", "11 FF 0A 1C 01", "11 FF 0A 2C 01 01"],
        ),
        ("feature 0x8320", &["11 FF 0B 0C", "11 FF 0B 1C 01"]),
        (
            "onboard profiles",
            &[
                "11 FF 11 1C 01",
                "11 FF 11 3C 01",
                "11 FF 12 6C",
                "11 FF 12 0C",
            ],
        ),
        (
            "firmware update and bootloader",
            &[
                "11 FF 13 0C",
                "11 FF 14 1C",
                "11 FF 15 0C",
                "11 FF 16 1C",
                "11 FF 17 0C",
            ],
        ),
        (
            "device reset, hidden features, manufacturing data",
            &[
                "11 FF 18 0C",
                "11 FF 19 1C",
                "11 FF 1A 0C",
                "11 FF 1B 1C",
                "11 FF 1C 0C",
            ],
        ),
        (
            "pairing and receiver pairing records",
            &[
                "10 FF 80 B2 01 00 00",
                "10 FF 82 B5 20 00 00",
                "10 FF 83 B5 20 00 00",
            ],
        ),
        (
            "configuration change cookie",
            &["11 FF 1D 0C", "11 FF 1D 1C 01"],
        ),
        (
            "any message to a Centurion headset",
            &["50 23 05 00 00 0C 00 03", "51 05 00 00 0C 00 03"],
        ),
    ];
    for (what, examples) in rows {
        for m in examples {
            let mut m = h(m);
            if matches!(m[0], 0x50 | 0x51) {
                m.resize(64, 0);
            }
            assert!(gate.check(&m).is_err(), "{what}: {m:02X?}");
        }
    }
    // The timer's write below 0x1F20 version 2 (question 4), on a G535 and a G935.
    for version in [0u8, 1] {
        let gate = gate_with(&[(0x1F20, 5, version)]);
        let m = h("11 FF 05 2C 0A");
        assert!(gate.check(&m).is_err());
        let at = HashMap::from([((0xFF, 5), 0x1F20)]);
        let versions = HashMap::from([((0xFF, 5), version)]);
        assert!(in_section_11(&m, &at, &versions));
    }
    // The lookups of what section 11 names can't be sent either.
    for number in [
        0x8010u16, 0x8320, 0x8101, 0x00C0, 0x00C1, 0x00C2, 0x00C3, 0x00D0, 0x1802, 0x1E00, 0x1806,
        0x1800, 0x1805, 0x0020,
    ] {
        assert!(
            gate.check(&protocol::find_feature(0xFF, number)).is_err(),
            "{number:04x}"
        );
    }
    // What logitech-hidpp.md's section 11 forbids, on a headset's gate too.
    let mut lighting = Gate::headset();
    let mut at = HashMap::new();
    learn_all(&mut lighting, 0xFF, &mut at);
    lighting.claimed(0xFF, feature::ZONES);
    for m in section_11_examples() {
        assert!(lighting.check(&m).is_err(), "{}", hx(&m));
    }
}

#[test]
fn what_section_11_reads_as_forbidden_the_gate_refuses() {
    // The oracle's rows, run against every function of every feature it names.
    let features: Vec<(u16, u8, u8)> = vec![
        (0x8300, 7, 0),
        (0x8310, 6, 1),
        (0x1F20, 8, 4),
        (0x8010, 0x0A, 0),
        (0x8320, 0x0B, 0),
    ];
    let gate = gate_with(&features);
    let (mut at, mut versions) = (HashMap::new(), HashMap::new());
    for &(number, index, version) in &features {
        at.insert((0xFF, index), number);
        versions.insert((0xFF, index), version);
    }
    let mut dice = Dice(0x5EED_8300);
    for &(_, index, _) in &features {
        for function in 0..16u8 {
            for _ in 0..64 {
                let params: Vec<u8> = (0..16)
                    .map(|_| if dice.below(3) == 0 { dice.byte() } else { 0 })
                    .collect();
                let m = protocol::request(0xFF, index, function, &params);
                if in_section_11(&m, &at, &versions) {
                    assert!(gate.check(&m).is_err(), "{}", hx(&m));
                }
                if gate.check(&m).is_ok() {
                    assert!(in_section_6(&m, &at, &versions), "{}", hx(&m));
                }
            }
        }
    }
}

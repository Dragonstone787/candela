//! The light of Creative's Sound BlasterX G6, a USB sound card: its logo, in one
//! colour.
//!
//! **Experimental.** Nobody has run it on a real G6 yet. Built from
//! `docs/protocols/creative-g6.md` (section numbers in comments are its) and
//! Candela's own code alone.
//!
//! The protocol in short: `00` and 64 bytes out on HID interface 4: `5A`, the command
//! group (`3A` is the light), how many bytes follow, then those. The G6 answers every
//! message. A colour takes three: light on, still colour, the colour itself; black is
//! its light off.
//!
//! The quirks:
//!
//! - It writes every change to its flash half a second after the last one, and has no
//!   message that isn't saved (section 8). So it only gets lighting that stands still
//!   ([`candela_core::OutputMode::Still`]): the service sends a colour once it has
//!   settled, and seldom. The driver sends only what differs from what it set itself.
//! - It isn't asked what it shows: no public driver sends the two reads the firmware
//!   has (question 7), so they can't go out. At the start the driver knows nothing,
//!   says so in a note, and sends the first colour whole: light on, still colour and
//!   colour, all within the half second, so the G6 writes once.
//! - An answer that takes longer than [`WAIT`] ends the try (question 9): a real G6
//!   answers in about a millisecond, and a slow one mustn't spread the messages of
//!   one colour over two writes.
//! - Nothing goes out at start, at stop or before the PC sleeps: the G6 keeps the last
//!   colour by itself. Section 7 would put the owner's colour back at stop; that is one
//!   more write each time Candela stops and starts, so the driver doesn't.
//! - The same interface takes the sound settings. Only the four messages of section 6
//!   that change the light pass [`allowed`].
//! - Another program may change the light meanwhile: the driver doesn't notice, and
//!   sends a colour again only when it changes, or after Candela started again.

use crate::SupportedDevice;
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo, classify};
use crate::laptop_usb::{self, open_lighting, refused, report_len};
use crate::read_only::{answer, describe, drain};
use candela_core::sleep::{NOTE_SAVES_EVERY_COMMAND, SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb, StillWear,
    ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;
use std::time::Duration;

pub const DRIVER: &str = "creative_g6";

const INTERFACE: i32 = 4;

pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "Creative",
    name: "Sound BlasterX G6",
    vid: 0x041E,
    pid: Some(0x3256),
    interface: Some(INTERFACE),
    usage_page: None,
    usage: None,
    collection: None,
    experimental: true,
}];

/// The least time between two colours (section 8).
const EVERY: Duration = Duration::from_secs(2);
/// How long an answer may take (question 9): the three messages of a colour must all
/// be out within the half second after which the G6 saves a change, so they end in
/// one write. A real G6 answers in about a millisecond.
const WAIT: Duration = Duration::from_millis(100);

/// A report as hidapi takes it: a zero for "no report id" and 64 bytes.
const LEN: usize = 65;

const NOTE_UNKNOWN: &str =
    "Which colour it shows can't be read: Candela knows it once it has set one.";

const ON: &[u8] = &[0x5A, 0x3A, 0x02, 0x06, 0x01];
const OFF: &[u8] = &[0x5A, 0x3A, 0x02, 0x06, 0x00];
const STILL: &[u8] = &[0x5A, 0x3A, 0x06, 0x04, 0x00, 0x03, 0x01, 0x00, 0x01, 0x00];

/// The allow-list (section 11): the four messages of section 6 that change the light,
/// the colour at full brightness. Not the two reads, which no public driver sends
/// (question 7).
fn allowed(report: &[u8]) -> bool {
    let Some(light) = report.strip_prefix(&[0, 0x5A, 0x3A]) else {
        return false;
    };
    let fill = match light {
        [0x02, 0x06, 0 | 1, fill @ ..]
        | [0x06, 0x04, 0, 3, 1, 0, 1, 0, fill @ ..]
        | [0x09, 0x0A, 0, 3, 1, 1, 0xFF, _, _, _, fill @ ..] => fill,
        _ => return false,
    };
    report.len() == LEN && fill.iter().all(|&b| b == 0)
}

/// What Candela set on the G6 since the start, as far as the G6 confirmed it; `None`:
/// not known.
#[derive(Default)]
struct Shown {
    on: Option<bool>,
    /// Brightness, blue, green, red: the order it takes them in.
    colour: Option<[u8; 4]>,
    /// It was set to a still colour: until then it may show a moving pattern.
    still: bool,
}

struct G6<I> {
    io: I,
    info: DeviceInfo,
    zones: [ZoneInfo; 1],
    /// `None`: nothing is known of what it shows.
    shown: Option<Shown>,
}

impl<I: HidIo> G6<I> {
    fn new(io: I, info: DeviceInfo) -> Self {
        Self {
            io,
            info,
            zones: [ZoneInfo::new("Logo", 1, ZoneLayout::Single)],
            shown: None,
        }
    }

    /// The only write: a message, and what `wanted` takes from its answer.
    fn ask<T>(&mut self, message: &[u8], wanted: impl Fn(&[u8]) -> Option<T>) -> DeviceResult<T> {
        let mut report = [0; LEN];
        report[1..=message.len()].copy_from_slice(message);
        if !allowed(&report) {
            let why = refused(&report, "not a message for the light");
            tracing::error!("{}: {why}", self.info.name);
            return Err(DeviceError::Protocol(why));
        }
        // An answer that came late must not count for this message.
        drain(&mut self.io).map_err(classify)?;
        self.io.write(&report).map_err(classify)?;
        answer(&mut self.io, WAIT, |r| match verdict(r, message) {
            Some(status) if status != 0 => Some(Err(status)),
            _ => wanted(r).map(Ok),
        })
        .map_err(classify)?
        .map_err(|status| {
            DeviceError::Protocol(format!("it refused a message (status {status:02X})"))
        })
    }

    /// A change, which counts once the G6 has confirmed it.
    fn set(&mut self, message: &[u8]) -> DeviceResult<()> {
        self.ask(message, |r| (verdict(r, message) == Some(0)).then_some(()))
    }

    /// Brings the light to `want` with no more messages than that takes.
    fn change(&mut self, shown: &mut Shown, want: Rgb) -> DeviceResult<()> {
        if want == Rgb::BLACK {
            if shown.on != Some(false) {
                self.set(OFF)?;
                shown.on = Some(false);
            }
            return Ok(());
        }
        let colour = [0xFF, want.b, want.g, want.r];
        if shown.on == Some(true) && shown.colour == Some(colour) {
            return Ok(());
        }
        if shown.on != Some(true) {
            self.set(ON)?;
            shown.on = Some(true);
        }
        if !shown.still {
            self.set(STILL)?;
            shown.still = true;
        }
        if shown.colour != Some(colour) {
            let [br, b, g, r] = colour;
            self.set(&[0x5A, 0x3A, 0x09, 0x0A, 0, 3, 1, 1, br, b, g, r])?;
            shown.colour = Some(colour);
        }
        Ok(())
    }
}

/// The status in the G6's answer to `message` (section 5): 0 is done. `None`: `r` is
/// something else.
fn verdict(r: &[u8], message: &[u8]) -> Option<u8> {
    match r {
        [0x5A, 0x02, _, group, status, sub, ..] if [*group, *sub] == [message[1], message[3]] => {
            Some(*status)
        }
        _ => None,
    }
}

impl<I: HidIo> Device for G6<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let caps = Capabilities::still(EVERY)
            .with_note("Untested. Still colours only: it saves each one.")
            .with_note("Keeps the last colour when Candela stops.");
        match self.shown {
            Some(_) => caps,
            None => caps.with_note(NOTE_UNKNOWN),
        }
    }

    /// Nothing goes out before there is a colour.
    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let &[want] = colors else {
            return Err(DeviceError::Protocol(
                "a frame of the wrong length for one light".into(),
            ));
        };
        // Taken: after an error nothing is sure, and the next try sends it all.
        let mut shown = self.shown.take().unwrap_or_default();
        self.change(&mut shown, want)?;
        self.shown = Some(shown);
        Ok(())
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    /// It stores every change for certain (section 8), in one record.
    fn still_wear(&self) -> StillWear {
        StillWear::STORES
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(NOTE_SAVES_EVERY_COMMAND)
    }

    /// Never, as it would be saved.
    fn show_sleep(&mut self, _: &SleepShow<'_>) -> DeviceResult<()> {
        Err(DeviceError::Unsupported(
            "it saves every change, so nothing is sent for the sleep".into(),
        ))
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.shown = None;
        Ok(())
    }
}

/// The interface whose collections may take the messages (section 3).
fn lighting(interface: i32) -> bool {
    interface == INTERFACE
}

fn may(i: &hidapi::DeviceInfo) -> bool {
    lighting(i.interface_number())
}

/// Windows lists every collection of the interface; the messages go to the one with
/// output reports without an id (section 3).
fn takes_messages(descriptor: &[u8]) -> Result<(), String> {
    match report_len(descriptor, Kind::Output, 0) {
        Some(_) => Ok(()),
        None => Err("its interface 4 has no output report without an id".into()),
    }
}

/// The collection a device of this driver is named after, its id in the settings,
/// when detection matched `info`: the one [`open`] opens
/// ([`crate::laptop_usb::named_after`]), so a device that couldn't be opened is
/// known by the id it has when it is.
pub(crate) fn named_after(api: &HidApi, info: &hidapi::DeviceInfo) -> hidapi::DeviceInfo {
    laptop_usb::named_after(api, info, may, takes_messages)
}

/// Opens interface 4; sends nothing.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let (io, found, ()) = open_lighting(api, info, may, takes_messages)?;
    let id = hid_util::device_id(DRIVER, &found);
    let name = (entry.vendor, entry.name);
    let info = describe(&found, id, name, DeviceKind::Other, DRIVER);
    Ok(Box::new(G6::new(io, info)))
}

/// Against the golden packets of section 13 and the forbidden list of section 11.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::laptop_usb::tests::descriptor;
    use crate::read_only::testing::{Answering, packet, test_info, written};
    use std::sync::{Arc, Mutex};

    const ORANGE: Rgb = Rgb::new(255, 128, 0);
    const TINT: Rgb = Rgb::new(0x12, 0x34, 0x56);

    const IS_ON: &str = "5A 3A 01 07";
    const WHICH: &str = "5A 3A 06 0B 00 03 01 01 01";
    const LIGHT_ON: &str = "5A 3A 02 06 01";
    const LIGHT_OFF: &str = "5A 3A 02 06 00";
    const PREPARE: &str = "5A 3A 06 04 00 03 01 00 01 00";
    const AN_ORANGE: &str = "5A 3A 09 0A 00 03 01 01 FF 00 80 FF";
    const A_TINT: &str = "5A 3A 09 0A 00 03 01 01 FF 56 34 12";
    const ALL: [&str; 4] = [LIGHT_ON, LIGHT_OFF, PREPARE, AN_ORANGE];

    /// A G6 that answers as section 5 says.
    struct Fake {
        on: bool,
        /// What it shows: `br bb gg rr`.
        colour: String,
        /// What it says to a change.
        status: &'static str,
        silent: bool,
    }

    impl Fake {
        fn says(&mut self, report: &[u8]) -> Vec<Vec<u8>> {
            if self.silent {
                return Vec::new();
            }
            let sub = report[4];
            if self.status == "00" && sub == 0x06 {
                self.on = report[5] == 1;
            } else if self.status == "00" && sub == 0x0A {
                let hex: Vec<_> = report[9..13].iter().map(|b| format!("{b:02X}")).collect();
                self.colour = hex.join(" ");
            }
            let reply = format!("5A 02 03 3A {} {sub:02X}", self.status);
            // The volume knob or another program's answer may come first.
            vec![
                packet("5A 02 03 12 83 0A", 64),
                packet("01 02", 64),
                packet(&reply, 64),
            ]
        }
    }

    type Rule = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;

    fn g6(on: bool, colour: &str) -> (G6<Answering<Rule>>, Arc<Mutex<Fake>>) {
        let fake = Arc::new(Mutex::new(Fake {
            on,
            colour: colour.into(),
            status: "00",
            silent: false,
        }));
        let f = Arc::clone(&fake);
        let io = Answering {
            mock: MockIo::new(),
            rule: Box::new(move |r: &[u8]| f.lock().unwrap().says(r)) as Rule,
        };
        (G6::new(io, test_info(DRIVER)), fake)
    }

    /// What went out since the last look; all of it as output reports.
    fn sent(d: &G6<Answering<Rule>>) -> Vec<Vec<u8>> {
        let mock = &d.io.mock;
        assert!(mock.features().is_empty() && mock.control_outputs().is_empty());
        let out = mock.writes();
        mock.clear();
        out
    }

    fn messages<const N: usize>(hex: [&str; N]) -> [Vec<u8>; N] {
        hex.map(|m| written(m, 64))
    }

    #[test]
    fn a_session_matches_the_golden_packets() {
        let (mut d, fake) = g6(false, "80 00 00 FF");
        d.start().unwrap();
        assert!(sent(&d).is_empty(), "nothing at start");
        // Nothing is asked: the first colour goes out whole.
        d.write_frame(&[ORANGE]).unwrap();
        assert_eq!(sent(&d), messages([LIGHT_ON, PREPARE, AN_ORANGE]));
        // The same colour sends nothing, a new one only itself.
        d.write_frame(&[ORANGE]).unwrap();
        assert!(sent(&d).is_empty());
        d.write_frame(&[TINT]).unwrap();
        assert_eq!(sent(&d), messages([A_TINT]));
        // Off, and on again with the colour it still has.
        d.write_frame(&[Rgb::BLACK]).unwrap();
        d.write_frame(&[Rgb::BLACK]).unwrap();
        assert_eq!(sent(&d), messages([LIGHT_OFF]));
        d.write_frame(&[TINT]).unwrap();
        assert_eq!(sent(&d), messages([LIGHT_ON]));
        d.write_frame(&[Rgb::BLACK]).unwrap();
        d.write_frame(&[ORANGE]).unwrap();
        assert_eq!(sent(&d), messages([LIGHT_OFF, LIGHT_ON, AN_ORANGE]));
        d.stop().unwrap();
        assert!(sent(&d).is_empty(), "nothing at stop");
        assert_eq!(fake.lock().unwrap().colour, "FF 00 80 FF");
    }

    /// Before: the driver read what the G6 showed and sent nothing it showed already.
    /// Now nothing is read (question 7): after each start the first colour goes out
    /// whole, and Candela says meanwhile that it doesn't know the colour.
    #[test]
    fn after_a_start_nothing_is_known_and_nothing_is_read() {
        let (mut d, _) = g6(true, "FF 00 80 FF");
        let unknown = |d: &G6<_>| d.capabilities().notes.iter().any(|n| n == NOTE_UNKNOWN);
        assert!(unknown(&d));
        d.write_frame(&[ORANGE]).unwrap();
        assert_eq!(sent(&d), messages([LIGHT_ON, PREPARE, AN_ORANGE]));
        assert!(!unknown(&d));
        // Started again: it may have been changed meanwhile.
        d.stop().unwrap();
        d.start().unwrap();
        assert!(unknown(&d));
        d.write_frame(&[ORANGE]).unwrap();
        assert_eq!(sent(&d), messages([LIGHT_ON, PREPARE, AN_ORANGE]));
        d.write_frame(&[TINT]).unwrap();
        assert_eq!(sent(&d), messages([A_TINT]));
        // Black first: off, once.
        let (mut d, fake) = g6(true, "FF 00 80 FF");
        d.write_frame(&[Rgb::BLACK]).unwrap();
        d.write_frame(&[Rgb::BLACK]).unwrap();
        assert_eq!(sent(&d), messages([LIGHT_OFF]));
        assert!(!fake.lock().unwrap().on);
        d.write_frame(&[ORANGE]).unwrap();
        assert_eq!(sent(&d), messages([LIGHT_ON, PREPARE, AN_ORANGE]));
    }

    /// A G6 that answers too late: only the first message goes out, so the messages of
    /// one colour can't spread over two writes.
    #[test]
    fn an_answer_may_take_a_tenth_of_a_second() {
        assert!(WAIT <= Duration::from_millis(100));
        /// Notes the longest wait for an answer.
        struct Timed(Answering<Rule>, Arc<Mutex<i32>>);
        impl HidIo for Timed {
            fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
                self.0.write(data)
            }
            fn read_timeout(&mut self, buf: &mut [u8], ms: i32) -> DeviceResult<usize> {
                let mut longest = self.1.lock().unwrap();
                *longest = (*longest).max(ms);
                self.0.read_timeout(buf, ms)
            }
            fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
                self.0.send_feature_report(data)
            }
            fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
                self.0.get_feature_report(buf)
            }
        }
        let (inner, fake) = g6(false, "FF 00 00 FF");
        let longest = Arc::new(Mutex::new(0));
        let mut d = G6::new(Timed(inner.io, Arc::clone(&longest)), test_info(DRIVER));
        fake.lock().unwrap().silent = true;
        let began = std::time::Instant::now();
        assert!(matches!(d.write_frame(&[ORANGE]), Err(DeviceError::Timeout)));
        assert!(began.elapsed() < Duration::from_millis(400));
        let waited = *longest.lock().unwrap();
        assert!((1..=100).contains(&waited), "{waited} ms");
        assert_eq!(d.io.0.mock.writes(), messages([LIGHT_ON]));
    }

    #[test]
    fn without_an_answer_nothing_more_goes_out() {
        let (mut d, fake) = g6(true, "FF 00 00 FF");
        fake.lock().unwrap().silent = true;
        for _ in 0..2 {
            let r = d.write_frame(&[ORANGE]);
            assert!(matches!(r, Err(DeviceError::Timeout)), "{r:?}");
            assert_eq!(sent(&d), messages([LIGHT_ON]));
        }
        // Lost on the way later on: the next try sends it all.
        fake.lock().unwrap().silent = false;
        d.write_frame(&[ORANGE]).unwrap();
        assert_eq!(sent(&d), messages([LIGHT_ON, PREPARE, AN_ORANGE]));
        fake.lock().unwrap().silent = true;
        assert!(d.write_frame(&[TINT]).is_err());
        assert_eq!(sent(&d), messages([A_TINT]));
        fake.lock().unwrap().silent = false;
        d.write_frame(&[ORANGE]).unwrap();
        assert_eq!(sent(&d), messages([LIGHT_ON, PREPARE, AN_ORANGE]));
    }

    #[test]
    fn a_refusal_ends_the_try() {
        let (mut d, fake) = g6(false, "FF 00 00 FF");
        fake.lock().unwrap().status = "83";
        let r = d.write_frame(&[ORANGE]);
        assert!(matches!(&r, Err(DeviceError::Protocol(e)) if e.contains("83")));
        assert_eq!(sent(&d), messages([LIGHT_ON]));
        fake.lock().unwrap().status = "00";
        d.write_frame(&[ORANGE]).unwrap();
        assert_eq!(sent(&d).len(), 3);
    }

    #[test]
    fn nothing_moves_and_nothing_is_sent_for_a_sleep() {
        let (mut d, _) = g6(true, "FF 00 00 FF");
        let caps = d.capabilities();
        assert_eq!(caps.output.still(), Some(Duration::from_secs(2)));
        assert!(caps.output.max_fps().is_none() && caps.keepalive_ms.is_none());
        assert_eq!(d.resend(), Resend::NEVER);
        assert_eq!(d.still_wear(), StillWear::STORES, "the service's slower pace");
        assert!(!d.sleep_lighting().any());
        assert!(d.show_sleep(&SleepShow::Off).is_err());
        assert!(d.write_frame(&[]).is_err() && d.write_frame(&[TINT; 2]).is_err());
        d.keepalive().unwrap();
        d.forget_shown();
        assert!(sent(&d).is_empty());
    }

    #[test]
    fn nothing_but_the_four_messages_can_go_out() {
        for m in ALL {
            let good = written(m, 64);
            assert!(allowed(&good), "{m}");
            assert!(!allowed(&good[1..]) && !allowed(&[&good[..], &[0]].concat()));
            // Any one byte changed: another command group (the sound settings),
            // subcommand, length or value.
            for at in 0..LEN {
                for b in (0..=255u8).filter(|&b| b != good[at]) {
                    let mut r = good.clone();
                    r[at] = b;
                    let colour = m == AN_ORANGE && (10..13).contains(&at);
                    let switch = (m == LIGHT_ON || m == LIGHT_OFF) && at == 5 && b < 2;
                    assert_eq!(allowed(&r), colour || switch, "{m}: byte {at} = {b:02x}");
                }
            }
        }
        // Every group with every subcommand, with nothing after it.
        for group in 0..=255u8 {
            for sub in 0..=255u8 {
                let r = written(&format!("5A {group:02X} 01 {sub:02X}"), 64);
                assert!(!allowed(&r), "{group:02X} {sub:02X}");
            }
        }
        // The two reads, which no public driver sends (question 7), and the lighting
        // subcommands section 11 names, in the shapes of the others.
        for m in [IS_ON, WHICH] {
            assert!(!allowed(&written(m, 64)), "{m}");
        }
        for sub in ["07", "0B", "08", "14", "19", "15"] {
            for m in ALL {
                let mut words: Vec<&str> = m.split(' ').collect();
                words[3] = sub;
                assert!(!allowed(&written(&words.join(" "), 64)), "{words:?}");
            }
        }
        assert!(!allowed(&[]) && !allowed(&[0; LEN]));
        // And the driver asks: refused before the G6 sees it.
        let (mut d, _) = g6(true, "FF 00 00 FF");
        assert!(d.set(&[0x5A, 0x3A, 0x02, 0x08, 0x01]).is_err());
        assert!(d.set(&[0x5A, 0x12, 0x02, 0x06, 0x01]).is_err());
        assert!(d.set(&[0x5A, 0x3A, 0x01, 0x07]).is_err());
        assert!(d.set(&[0x5A, 0x3A, 0x06, 0x0B, 0x00, 0x03, 0x01, 0x01, 0x01]).is_err());
        assert!(sent(&d).is_empty());
    }

    #[test]
    fn only_interface_4_is_opened() {
        let [e] = SUPPORTED else { panic!() };
        assert_eq!((e.vid, e.pid), (0x041E, Some(0x3256)));
        assert_eq!(e.interface, Some(4));
        assert!(e.experimental);
        assert!(takes_messages(&descriptor(Kind::Output, None, 64)).is_ok());
        assert!(takes_messages(&descriptor(Kind::Input, None, 64)).is_err());
        assert!(takes_messages(&descriptor(Kind::Output, Some(1), 64)).is_err());
    }

    /// The G6 is named after the collection `open` opens, its id in the settings: on
    /// Windows, which lists each collection of interface 4 on its own, the one with
    /// output reports without an id (the second here), not the first that detection
    /// matched; on Linux the interface's node. Detection gives the settings that
    /// collection's ids (`crate::NAMED_AFTER`).
    #[test]
    fn the_g6_is_named_after_the_collection_that_takes_the_messages() {
        use crate::laptop_usb::tests::{Listed, matched_and_named};
        let fits = descriptor(Kind::Output, None, 64);
        let other = descriptor(Kind::Input, Some(0x01), 16);
        let lit = |l: &Listed| lighting(l.iface);
        let windows = [
            Listed { iface: 4, page: 0xFF00, usage: 1, path: r"\\?\hid#vid_041e&pid_3256&mi_04&col01#8&2f3a1b&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}", desc: other.clone() },
            Listed { iface: 4, page: 0xFF01, usage: 1, path: r"\\?\hid#vid_041e&pid_3256&mi_04&col02#8&2f3a1b&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}", desc: fits.clone() },
        ];
        assert_eq!(matched_and_named(DRIVER, (0x041E, 0x3256), &windows, lit, takes_messages), (0, 1));
        // Report ids are global: the collection without them comes first.
        let whole = [fits, other].concat();
        let linux = [
            Listed { iface: 4, page: 0xFF00, usage: 1, path: "/dev/hidraw6", desc: whole.clone() },
            Listed { iface: 4, page: 0xFF01, usage: 1, path: "/dev/hidraw6", desc: whole },
        ];
        let (matched, named) = matched_and_named(DRIVER, (0x041E, 0x3256), &linux, lit, takes_messages);
        assert_eq!(linux[matched].path, linux[named].path);
    }
}

//! AMD Wraith Prism: the lights of AMD's CPU cooler over its USB cable (logo, fan and
//! a ring of 15). Its fan is a plain header fan and isn't on USB.
//!
//! **Experimental.** Nobody has run it on a cooler yet. Built from
//! `docs/protocols/amd-wraith-prism.md` (section numbers in comments are its) and
//! Candela's own code alone.
//!
//! The protocol in short: `00` and 64 bytes out, and the cooler answers every message
//! with 64 bytes, read before the next one goes out. `41 03` with an apply hands the
//! LEDs to Candela, `C0 01` sets colours by LED number, and a stop loads the cooler's
//! stored lighting (`50 00`) and hands the LEDs back.
//!
//! The quirks:
//!
//! - What the answers hold isn't known, except the version's: any report counts, and
//!   what still waits is dropped before each message.
//! - Only the messages of [`allowed`] can go out: no save, no built-in effect and no
//!   fan strobe.
//! - With its RGB header cable plugged in as well, two hosts drive the same LEDs and
//!   the colours mix: use one of the two.
//! - Where the ring starts and which way round it runs isn't certain: two options.

use crate::hid_util::{self, HidIo, classify};
use crate::read_only::{answer, describe, drain};
use crate::{SupportedDevice, laptop_usb};
use candela_core::device::OPTION_GROUP_LAYOUT;
use candela_core::sleep::{self, SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult, Rgb,
    ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;
use std::time::Duration;

pub const DRIVER: &str = "amd_wraith_prism";

pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "AMD",
    name: "Wraith Prism",
    vid: 0x2516,
    pid: Some(0x0051),
    interface: Some(1),
    usage_page: Some(0xFF00),
    usage: None,
    collection: None,
    experimental: true,
}];

const VERSION: &[u8] = &[0x12, 0x20];
const LOAD_STORED: &[u8] = &[0x50, 0x00];
const HOST: &[u8] = &[0x41, 0x03];
const COOLER: &[u8] = &[0x41, 0x00];
const APPLY: &[u8] = &[0x51, 0x28, 0x00, 0x00, 0xE0];
const START: [&[u8]; 2] = [HOST, APPLY];
const HAND_BACK: [&[u8]; 4] = [LOAD_STORED, HOST, COOLER, APPLY];

/// The LEDs of the two messages of a frame: logo and fan, then the ring in its order.
const LOGO_FAN: &[u8] = &[0x00, 0x01];
const RING: &[u8] = &[
    0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x10, 0x0F, 0x0E, 0x0D, 0x0C, 0x0B, 0x0A, 0x09,
];
const LEDS: usize = LOGO_FAN.len() + RING.len();

const WAIT: Duration = Duration::from_millis(100);
/// How often a message other than colours is tried.
const TRIES: usize = 3;
/// Colours without an answer in a row before the connection is given up.
const MISSES: u8 = 5;
const MAX_FPS: f32 = 30.0;

const OPTION_TURN: &str = "ring_turn";
const OPTION_REVERSE: &str = "ring_reverse";

fn padded(payload: &[u8]) -> [u8; 64] {
    let mut out = [0u8; 64];
    out[..payload.len()].copy_from_slice(payload);
    out
}

/// The colours of `leds`, one of the two lists above.
fn colours(leds: &[u8], colours: &[Rgb]) -> [u8; 64] {
    let mut out = vec![0xC0, 0x01, leds.len() as u8, 0];
    for (id, c) in leds.iter().zip(colours) {
        out.extend([*id, c.r, c.g, c.b]);
    }
    padded(&out)
}

/// The allow-list: exactly the messages of section 6.
fn allowed(p: &[u8; 64]) -> bool {
    let fixed = [VERSION, LOAD_STORED, HOST, COOLER, APPLY];
    fixed.iter().any(|m| *p == padded(m))
        || [LOGO_FAN, RING].iter().any(|leds| {
            let end = 4 + 4 * leds.len();
            p[..4] == [0xC0, 0x01, leds.len() as u8, 0]
                && p[4..end].iter().step_by(4).eq(leds.iter())
                && p[end..].iter().all(|&b| b == 0)
        })
}

struct WraithPrism<I> {
    io: I,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// What the logo and the fan, and the ring, show from Candela.
    shown: [Option<[u8; 64]>; 2],
    /// The LEDs are Candela's.
    taken: bool,
    missed: u8,
    turn: usize,
    reverse: bool,
}

impl<I: HidIo> WraithPrism<I> {
    fn open(io: I, info: DeviceInfo) -> DeviceResult<Self> {
        let zone =
            |name: &str, leds, layout, rect| ZoneInfo::new(name, leds, layout).with_rect(rect);
        let mut d = Self {
            io,
            info,
            zones: vec![
                zone("Logo", 1, ZoneLayout::Single, [0.4, 0.4, 0.2, 0.2]),
                zone("Fan", 1, ZoneLayout::Single, [0.2, 0.2, 0.6, 0.6]),
                zone("Ring", RING.len(), ZoneLayout::Ring, [0.0, 0.0, 1.0, 1.0]),
            ],
            shown: [None; 2],
            taken: false,
            missed: 0,
            turn: 0,
            reverse: false,
        };
        // Only a cooler that answers in the known form is sent anything else.
        let version = d.must(VERSION, |r| r.starts_with(VERSION))?;
        d.info.firmware = Some(
            version[8..]
                .iter()
                .step_by(2)
                .take(8)
                .take_while(|b| b.is_ascii_graphic())
                .map(|&b| char::from(b))
                .collect(),
        );
        tracing::info!("{}: firmware {:?}", d.info.name, d.info.firmware);
        Ok(d)
    }

    /// The only write: a message of the allow-list, and its answer.
    fn ask(&mut self, p: &[u8; 64], fits: impl Fn(&[u8]) -> bool) -> DeviceResult<[u8; 64]> {
        if !allowed(p) {
            let why = laptop_usb::refused(p, "not a message for this device");
            tracing::error!("{}: {why}", self.info.name);
            return Err(DeviceError::Protocol(why));
        }
        // An answer that came late mustn't count for this message.
        drain(&mut self.io).map_err(classify)?;
        let mut report = [0u8; 65];
        report[1..].copy_from_slice(p);
        self.io.write(&report).map_err(classify)?;
        answer(&mut self.io, WAIT, |r| {
            let mut out = [0u8; 64];
            let n = r.len().min(64);
            out[..n].copy_from_slice(&r[..n]);
            fits(r).then_some(out)
        })
        .map_err(classify)
    }

    /// A message that has to arrive.
    fn must(&mut self, m: &[u8], fits: impl Fn(&[u8]) -> bool) -> DeviceResult<[u8; 64]> {
        for _ in 1..TRIES {
            match self.ask(&padded(m), &fits) {
                Err(DeviceError::Timeout) => {}
                done => return done,
            }
        }
        self.ask(&padded(m), &fits)
    }

    /// The ring's colours in the order of [`RING`].
    fn ring(&self, leds: &[Rgb]) -> Vec<Rgb> {
        let n = leds.len();
        (0..n)
            .map(|i| {
                let i = if self.reverse { n - 1 - i } else { i };
                leds[(i + self.turn) % n]
            })
            .collect()
    }
}

impl<I: HidIo> Device for WraithPrism<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::live(MAX_FPS)
            .with_note("Untested. Nothing is saved on the cooler.")
            .with_note("Plug in its USB cable or its RGB cable, not both.")
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        self.missed = 0;
        self.taken = true;
        for m in START {
            self.must(m, |_| true)?;
        }
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != LEDS {
            return Err(DeviceError::Protocol(format!(
                "expected {LEDS} colours, got {}",
                colors.len()
            )));
        }
        if !self.taken {
            self.start()?;
        }
        let (middle, ring) = colors.split_at(LOGO_FAN.len());
        let messages = [colours(LOGO_FAN, middle), colours(RING, &self.ring(ring))];
        for (i, m) in messages.into_iter().enumerate() {
            if self.shown[i] == Some(m) {
                continue;
            }
            self.shown[i] = None;
            match self.ask(&m, |_| true) {
                Ok(_) => {
                    self.missed = 0;
                    self.shown[i] = Some(m);
                }
                // Not counted as shown: the next frame sends it again.
                Err(DeviceError::Timeout) => {
                    self.missed += 1;
                    if self.missed >= MISSES {
                        return Err(DeviceError::Disconnected);
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn forget_shown(&mut self) {
        self.shown = [None; 2];
    }

    fn options(&self) -> Vec<DeviceOption> {
        let last = (RING.len() - 1) as f64;
        vec![
            DeviceOption::number(
                OPTION_TURN,
                "Turn the ring",
                "Moves the ring's first LED, if patterns start in the wrong place.",
                (0.0, last, 1.0),
                "LEDs",
                self.turn as f64,
                0.0,
            )
            .in_group(OPTION_GROUP_LAYOUT),
            DeviceOption::boolean(
                OPTION_REVERSE,
                "Reverse the ring",
                "If patterns run round the ring the wrong way.",
                self.reverse,
                false,
            )
            .in_group(OPTION_GROUP_LAYOUT),
        ]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let checked = self
            .options()
            .iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?
            .check(value)?;
        if key == OPTION_TURN {
            self.turn = checked.as_f64().unwrap_or(0.0) as usize % RING.len();
        } else {
            self.reverse = checked.as_bool().unwrap_or(false);
        }
        Ok(())
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::off_and_dim().with_effect("own", "Its own lighting")
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            SleepShow::Effect("own") => self.stop(),
            _ => sleep::show_as_frames(self, show),
        }
    }

    /// Section 7's order: its stored lighting is loaded, then the LEDs are its own.
    fn stop(&mut self) -> DeviceResult<()> {
        self.forget_shown();
        if !self.taken {
            return Ok(());
        }
        for m in HAND_BACK {
            self.must(m, |_| true)?;
        }
        self.taken = false;
        Ok(())
    }
}

pub fn open(api: &HidApi, found: &hidapi::DeviceInfo) -> Result<Box<dyn Device>, String> {
    let io = hid_util::open_device(api, found)?;
    let id = hid_util::device_id(DRIVER, found);
    let info = describe(
        found,
        id,
        ("AMD", "Wraith Prism"),
        DeviceKind::Cooler,
        DRIVER,
    );
    let d = WraithPrism::open(io, info).map_err(|e| format!("AMD Wraith Prism: {e}"))?;
    Ok(Box::new(d))
}

/// Against the golden packets of section 13 and the forbidden list of section 11.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{Answering, packet, test_info, written};
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    const RED: Rgb = Rgb::new(255, 0, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 255);
    const TINT: Rgb = Rgb::new(0x20, 0xC0, 0x10);
    const RING_TINT: &str = "C0 01 0F 00 08 20 C0 10 07 20 C0 10 06 20 C0 10 05 20 C0 10 \
        04 20 C0 10 03 20 C0 10 02 20 C0 10 10 20 C0 10 0F 20 C0 10 0E 20 C0 10 0D 20 C0 10 \
        0C 20 C0 10 0B 20 C0 10 0A 20 C0 10 09 20 C0 10";

    type Rule = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;

    /// An open cooler and the switch that silences it.
    fn cooler() -> (WraithPrism<Answering<Rule>>, Arc<AtomicBool>) {
        let silent = Arc::new(AtomicBool::new(false));
        let quiet = Arc::clone(&silent);
        let rule: Rule = Box::new(move |w| match w[1] {
            _ if quiet.load(Ordering::Relaxed) => Vec::new(),
            0x12 => vec![packet(
                "12 20 00 00 00 00 00 00 56 00 31 00 2E 00 30 00 31 00 2E 00 30 00 30 00",
                64,
            )],
            // What the others answer isn't known.
            _ => vec![packet("AB", 64)],
        });
        let io = Answering {
            mock: MockIo::new(),
            rule,
        };
        (WraithPrism::open(io, test_info(DRIVER)).unwrap(), silent)
    }

    fn sent(d: &WraithPrism<Answering<Rule>>) -> Vec<Vec<u8>> {
        let out = d.io.mock.writes();
        d.io.mock.clear();
        out
    }

    fn frame(logo: Rgb, fan: Rgb, ring: Rgb) -> Vec<Rgb> {
        let mut out = vec![logo, fan];
        out.extend([ring; 15]);
        out
    }

    #[test]
    fn a_session_matches_the_golden_packets() {
        let (mut d, _) = cooler();
        assert_eq!(d.info.firmware.as_deref(), Some("V1.01.00"));
        assert_eq!(sent(&d), [written("12 20", 64)]);
        // Never started, nothing to hand back.
        d.stop().unwrap();
        assert!(sent(&d).is_empty());

        d.start().unwrap();
        let apply = written("51 28 00 00 E0", 64);
        assert_eq!(sent(&d), [written("41 03", 64), apply.clone()]);

        d.write_frame(&frame(RED, BLUE, TINT)).unwrap();
        let logo_fan = written("C0 01 02 00 00 FF 00 00 01 00 00 FF", 64);
        let ring = written(RING_TINT, 64);
        assert_eq!(sent(&d), [logo_fan, ring.clone()]);
        // Only what changed.
        d.write_frame(&frame(RED, BLUE, TINT)).unwrap();
        assert!(sent(&d).is_empty());
        d.write_frame(&frame(RED, RED, TINT)).unwrap();
        assert_eq!(sent(&d).len(), 1);
        d.forget_shown();
        d.write_frame(&frame(RED, RED, TINT)).unwrap();
        assert_eq!(sent(&d)[1], ring);

        let back = [
            written("50", 64),
            written("41 03", 64),
            written("41", 64),
            apply,
        ];
        d.stop().unwrap();
        assert_eq!(sent(&d), back);
        d.start().unwrap();
        sent(&d);
        d.show_sleep(&SleepShow::Effect("own")).unwrap();
        assert_eq!(sent(&d), back);
    }

    #[test]
    fn a_silent_cooler_ends_the_session() {
        let io = MockIo::new();
        assert!(WraithPrism::open(io.clone(), test_info(DRIVER)).is_err());
        assert_eq!(io.writes().len(), TRIES);
        // Neither is one that answers in another form.
        io.clear();
        let other = Answering {
            mock: io,
            rule: |_: &[u8]| vec![packet("FF AA", 64)],
        };
        assert!(WraithPrism::open(other, test_info(DRIVER)).is_err());

        let (mut d, silent) = cooler();
        d.start().unwrap();
        silent.store(true, Ordering::Relaxed);
        let ends = (0..MISSES).find_map(|_| d.write_frame(&frame(RED, RED, RED)).err());
        assert!(matches!(ends, Some(DeviceError::Disconnected)));
        // What wasn't answered goes out again.
        silent.store(false, Ordering::Relaxed);
        sent(&d);
        d.write_frame(&frame(RED, RED, RED)).unwrap();
        assert_eq!(sent(&d).len(), 2);
    }

    #[test]
    fn the_ring_can_be_turned_and_reversed() {
        let (mut d, _) = cooler();
        let ring: Vec<Rgb> = (0..15).map(|i| Rgb::new(i, 0, 0)).collect();
        let order = |d: &WraithPrism<_>| -> Vec<u8> { d.ring(&ring).iter().map(|c| c.r).collect() };
        assert_eq!(order(&d), (0..15).collect::<Vec<_>>());
        d.set_option(OPTION_TURN, &json!(2)).unwrap();
        assert_eq!(order(&d)[..3], [2, 3, 4]);
        assert_eq!(order(&d)[13..], [0, 1]);
        d.set_option(OPTION_REVERSE, &json!(true)).unwrap();
        d.set_option(OPTION_TURN, &json!(0)).unwrap();
        assert_eq!(order(&d), (0..15).rev().collect::<Vec<_>>());
        assert!(d.set_option(OPTION_TURN, &json!("far")).is_err());
        assert!(d.set_option("effect", &json!(1)).is_err());
    }

    #[test]
    fn nothing_else_can_be_sent() {
        let (mut d, _) = cooler();
        sent(&d);
        for first in 0..=255u8 {
            for second in 0..=255u8 {
                let fine = [VERSION, LOAD_STORED, HOST, COOLER].contains(&&[first, second][..]);
                assert_eq!(allowed(&padded(&[first, second])), fine);
            }
        }
        for bad in [
            "50 55",
            "50 00 01",
            "51 71 00 00 01",
            "51 96",
            "51 2C 01",
            "51 A0 01",
            "51 28 00 00 00",
            "51 28 01 00 E0",
            "41 80",
            "C0 01 01 00 00 FF 00 00",
            "C0 01 02 00 00 FF 00 00 11 00 00 FF",
            "C0 01 02 00 00 FF 00 00 01 00 00 FF 01",
            "C0 01 10 00",
        ] {
            let p: [u8; 64] = packet(bad, 64).try_into().unwrap();
            assert!(d.ask(&p, |_| true).is_err(), "{bad}");
        }
        assert!(sent(&d).is_empty());
    }
}

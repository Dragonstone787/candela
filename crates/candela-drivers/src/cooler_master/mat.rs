//! The MP750 mouse mats: one still colour, or off (section 16.3).
//!
//! The mats have no live mode: they store every change. So they only get lighting
//! that stands still ([`candela_core::OutputMode::Still`]), at the pace of a device
//! that stores ([`StillWear::STORES`]), and only the static mode and off: none of the
//! mat's own effects and no speed. Before a change the mat is asked what it shows,
//! and nothing goes out when it shows that already. Nothing goes out at the start, at
//! the end or for the sleep: the mat keeps the last colour by itself.

use super::wire::{self, Family, MAT_OFF, MAT_SPEEDS, MAT_STILL, Wire, message};
use crate::hid_util::HidIo;
use candela_core::sleep::{NOTE_SAVES_EVERY_COMMAND, SleepLighting, SleepShow};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceResult, Resend, Rgb, StillWear,
    ZoneInfo, ZoneLayout,
};
use std::time::Duration;

/// The least time between two colours.
const EVERY: Duration = Duration::from_secs(2);

/// What the mat says it shows (16.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Status {
    mode: u8,
    colour: Rgb,
    speed: u8,
}

impl Status {
    /// The answer `80 05`, mode, red, green, blue, speed; a mode of 16.3 only.
    fn read(answer: &[u8]) -> Option<Status> {
        match answer {
            [0x80, 0x05, mode @ 0..=5, r, g, b, speed, ..] => Some(Status {
                mode: *mode,
                colour: Rgb::new(*r, *g, *b),
                speed: *speed,
            }),
            _ => None,
        }
    }

    /// The colour it shows in a mode Candela sets: black when off.
    fn still(self) -> Option<Rgb> {
        match self.mode {
            MAT_OFF => Some(Rgb::BLACK),
            MAT_STILL => Some(self.colour),
            _ => None,
        }
    }
}

pub(super) struct Mat<I> {
    wire: Wire<I>,
    info: DeviceInfo,
    zones: [ZoneInfo; 1],
    /// What Candela gave it since the start; `None`: not known.
    told: Option<Rgb>,
}

impl<I: HidIo> Mat<I> {
    /// Asks the mat what it shows, and opens it only when the answer has the form of
    /// 16.3.
    pub(super) fn open(io: I, info: DeviceInfo) -> DeviceResult<Self> {
        let mut mat = Self {
            wire: Wire {
                io,
                family: Family::Mat,
            },
            info,
            zones: [ZoneInfo::new("Mat", 1, ZoneLayout::Single)],
            told: None,
        };
        mat.status()?;
        Ok(mat)
    }

    fn status(&mut self) -> DeviceResult<Status> {
        self.wire.ask(&message(wire::MAT_STATUS), Status::read)
    }
}

impl<I: HidIo> Device for Mat<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::still(EVERY)
            .with_note("Untested. Still colours only: it saves each one.")
            .with_note("Keeps the last colour when Candela stops.")
    }

    /// Nothing goes out before there is a colour.
    fn start(&mut self) -> DeviceResult<()> {
        self.told = None;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let &[want] = colors else {
            return Err(DeviceError::Protocol(
                "a frame of the wrong length for one light".into(),
            ));
        };
        if self.told == Some(want) {
            return Ok(());
        }
        // Taken: after an error nothing is sure.
        self.told = None;
        let has = self.status()?;
        if has.still() != Some(want) {
            // The speed means nothing to a still colour: the mat keeps its own when it
            // is one of 16.3's, else gets the slowest.
            let speed = Some(has.speed)
                .filter(|s| MAT_SPEEDS.contains(s))
                .unwrap_or(MAT_SPEEDS[0]);
            // No answer is read (16.3).
            self.wire.send(&wire::mat_set(want, speed))?;
        }
        self.told = Some(want);
        Ok(())
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    /// It stores every change for certain (16.3).
    fn still_wear(&self) -> StillWear {
        StillWear::STORES
    }

    fn forget_shown(&mut self) {
        self.told = None;
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(NOTE_SAVES_EVERY_COMMAND)
    }

    /// Never, as it would be stored.
    fn show_sleep(&mut self, _: &SleepShow<'_>) -> DeviceResult<()> {
        Err(DeviceError::Unsupported(
            "it saves every change, so nothing is sent for the sleep".into(),
        ))
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.told = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use crate::read_only::testing::{Answering, packet, test_info, written};
    use std::sync::{Arc, Mutex};

    type Rule = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;
    type Io = Answering<Rule>;

    const RED: Rgb = Rgb::new(255, 0, 0);
    const GREEN: Rgb = Rgb::new(0, 255, 0);

    /// A mat that answers its status with what `shows` holds, as hex after `80 05`.
    fn mat(shows: &str) -> (Mat<Io>, Arc<Mutex<String>>) {
        let status = Arc::new(Mutex::new(shows.to_string()));
        let answer = status.clone();
        let io = Answering {
            mock: MockIo::new(),
            rule: Box::new(move |m: &[u8]| {
                if m[1..] == packet("07", 64)[..] {
                    let hex = format!("80 05 {}", answer.lock().unwrap());
                    vec![packet(&hex, 64)]
                } else {
                    Vec::new()
                }
            }) as Rule,
        };
        (Mat::open(io, test_info("cooler_master")).unwrap(), status)
    }

    fn sent(m: &Mat<Io>) -> Vec<Vec<u8>> {
        let out = m.wire.io.mock.writes();
        m.wire.io.mock.clear();
        out
    }

    #[test]
    fn it_is_asked_first_and_told_only_what_it_doesnt_show() {
        // Blinking red at speed 80.
        let (mut m, status) = mat("02 FF 00 00 80");
        let ask = written("07", 64);
        assert_eq!(sent(&m), std::slice::from_ref(&ask), "the status of 16.8 when it opens");
        m.start().unwrap();
        assert!(sent(&m).is_empty(), "nothing at the start");

        // Static red, its own speed kept.
        m.write_frame(&[RED]).unwrap();
        assert_eq!(sent(&m), [ask.clone(), written("01 04 FF 00 00 80", 64)]);
        // The same again: not even asked.
        m.write_frame(&[RED]).unwrap();
        assert!(sent(&m).is_empty());

        // It shows green already (another program set it): asked, nothing set.
        *status.lock().unwrap() = "01 00 FF 00 80".into();
        m.write_frame(&[GREEN]).unwrap();
        assert_eq!(sent(&m), std::slice::from_ref(&ask));

        // Black is off, without a colour.
        m.write_frame(&[Rgb::BLACK]).unwrap();
        assert_eq!(sent(&m), [ask.clone(), written("00 04 00 00 00 80", 64)]);
        // Off already, whatever colour it keeps.
        let (mut m, _) = mat("00 12 34 56 FF");
        sent(&m);
        m.write_frame(&[Rgb::BLACK]).unwrap();
        assert_eq!(sent(&m), std::slice::from_ref(&ask));

        // After a forgotten state it is asked again; nothing at the end.
        m.forget_shown();
        m.write_frame(&[Rgb::BLACK]).unwrap();
        assert_eq!(sent(&m), [ask]);
        m.stop().unwrap();
        assert!(sent(&m).is_empty(), "nothing at the end");
    }

    #[test]
    fn a_speed_that_isnt_16_3s_becomes_the_slowest() {
        let (mut m, _) = mat("03 00 00 00 13");
        sent(&m);
        m.write_frame(&[GREEN]).unwrap();
        assert_eq!(sent(&m)[1], written("01 04 00 FF 00 FF", 64));
    }

    #[test]
    fn a_mat_that_answers_otherwise_is_not_opened() {
        for odd in ["06 FF 00 00 80", ""] {
            let rule: Rule = if odd.is_empty() {
                Box::new(|_| Vec::new())
            } else {
                let hex = format!("80 05 {odd}");
                Box::new(move |_| vec![packet(&hex, 64)])
            };
            let io = Answering {
                mock: MockIo::new(),
                rule,
            };
            assert!(Mat::open(io, test_info("cooler_master")).is_err(), "{odd}");
        }
    }

    #[test]
    fn it_gets_still_colours_at_the_pace_of_a_device_that_stores() {
        let (mut m, _) = mat("01 00 00 00 FF");
        let caps = m.capabilities();
        assert_eq!(caps.output.still(), Some(EVERY));
        assert_eq!(caps.output.max_fps(), None);
        assert_eq!(m.still_wear(), StillWear::STORES);
        assert_eq!(m.resend(), Resend::NEVER);
        assert!(m.own_effects().is_empty(), "none of the mat's effects");
        assert!(!m.sleep_lighting().off_and_dim);
        sent(&m);
        assert!(m.show_sleep(&SleepShow::Off).is_err());
        assert!(sent(&m).is_empty());
    }
}

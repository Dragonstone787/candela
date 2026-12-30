//! ROCCAT's wireless devices, each on its cable and through its receiver: the Vulcan
//! II Mini Air keyboard ([`mini`]) and the Kone Pro Air mouse ([`kone`]).
//!
//! **Experimental**, untested on real hardware. Built from the clean-room description
//! [`docs/protocols/roccat-air.md`](../../../../../docs/protocols/roccat-air.md) alone
//! (the section numbers in this folder are that file's) and Candela's own code.
//!
//! The two speak different protocols, and each has its own allow-list, asked right
//! before its only write. What goes out, in all:
//!
//! | When | Vulcan II Mini Air | Kone Pro Air |
//! |---|---|---|
//! | Start | live colours on for both layers, a black frame for each, "software is active" | "program is there" |
//! | a frame | its five parts, 10 ms after each | one report, at least 30 ms after the last |
//! | Stop | "software is gone" | "program is gone" |
//!
//! Whether the messages of Start and Stop are saved isn't known (section 14, question
//! 1), so they go out only then, never as a sign of life in between.
//!
//! # Nobody there
//!
//! They come and go in the same way, which is what this file does for both. A receiver
//! is there without its device, or with a sleeping one: Start then gets no answer, or
//! a refusal. Nothing more goes out for [`TRY_AGAIN`], then Start is tried again, until
//! it is answered; one that has never answered waits twice as long each time, up to
//! [`TRY_AGAIN_MAX`]. It is no error, or the service would open the receiver again and
//! again. On its cable a device doesn't sleep, so there the same silence is an error,
//! and while one is lit on its cable nothing goes out through a receiver (section 16.1).
//!
//! The ids both have while their firmware is written are never opened
//! (`models::NEVER_OPEN`).

mod kone;
mod mini;
#[cfg(test)]
mod tests;

use super::{Clock, DRIVER, models};
use crate::SupportedDevice;
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util;
use crate::laptop_usb::report_len;
use crate::read_only::{describe, report_descriptor};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult, Resend,
    Rgb, SleepLighting, ZoneInfo,
};
use hidapi::HidApi;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const MINI_CABLE: u16 = 0x6978;
const MINI_RECEIVER: u16 = 0x3AA9;
const KONE_CABLE: u16 = 0x2C92;
const KONE_RECEIVER: u16 = 0x2C8E;

/// Sections 2, 3 and 16.1, each matched on the collection that takes the colours.
pub(super) const ENTRIES: [SupportedDevice; 4] = [
    entry("Vulcan II Mini Air", MINI_CABLE, 1, 0x00FF),
    entry("Vulcan II Mini Air (wireless)", MINI_RECEIVER, 1, 0x00FF),
    entry("Kone Pro Air", KONE_CABLE, 1, 0xFF13),
    entry("Kone Pro Air (wireless)", KONE_RECEIVER, 2, 0xFF00),
];

const fn entry(name: &'static str, pid: u16, interface: i32, page: u16) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: models::ROCCAT,
        pid: Some(pid),
        interface: Some(interface),
        usage_page: Some(page),
        usage: Some(0x0001),
        collection: None,
        experimental: true,
    }
}

const VENDOR: &str = "ROCCAT";
/// Every report of theirs, both ways, without the 00 hidapi wants in front.
const LEN: usize = 64;
/// How often a message goes out that gets no answer (sections 5 and 16.2: up to five
/// times); once while the device is known not to answer.
const TRIES: usize = 5;
/// "Stop sending, try again after a few seconds" (sections 5 and 16.4).
const TRY_AGAIN: Duration = Duration::from_secs(5);
/// The longest pause for one that has never answered. Nobody has shown that its answers
/// look as described, nor that Start isn't saved (section 14, question 1): it must not
/// get one every few seconds for good.
const TRY_AGAIN_MAX: Duration = Duration::from_secs(60);
/// The service calls [`Device::keepalive`] every half of this while no frame goes out:
/// that is when a device that didn't answer gets its next try.
const KEEPALIVE: Duration = Duration::from_secs(10);

/// What the two differ in: their messages.
trait Talk: Send {
    const FPS: f32;
    const NOTES: &'static [&'static str];

    fn zones(&self) -> &[ZoneInfo];
    /// Tells the device that Candela is there, sending each message at most `tries`
    /// times. `false`: no answer, or a refusal.
    fn start(&mut self, tries: usize) -> DeviceResult<bool>;
    /// Shows one colour for each LED of the zones. `false` as above.
    fn frame(&mut self, colours: &[Rgb]) -> DeviceResult<bool>;
    /// Tells it that Candela is gone, if a `start` went out: also one that wasn't
    /// answered may have been taken.
    fn stop(&mut self, tries: usize) -> DeviceResult<()>;
    fn options(&self) -> Vec<DeviceOption> {
        Vec::new()
    }
    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let _ = value;
        Err(DeviceError::Unsupported(format!("no option {key}")))
    }
}

/// Where a device stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Stopped,
    /// Start goes out from this moment on.
    Waiting(Instant),
    /// It answered Start: frames go out.
    Lit,
}

/// One of the two as a device.
struct Air<T: Talk> {
    talk: T,
    info: DeviceInfo,
    /// Through its receiver.
    by_air: bool,
    /// Whether one of its kind is lit on its cable.
    cabled: &'static AtomicBool,
    state: State,
    /// By air: it didn't answer the last time.
    missing: bool,
    /// It has answered since it was opened, so silence means that it isn't there.
    known: bool,
    /// Until the next try, while it isn't known.
    pause: Duration,
    /// The latest colours, and those the device shows as far as Candela knows.
    frame: Option<Vec<Rgb>>,
    shown: Option<Vec<Rgb>>,
    clock: Clock,
}

impl<T: Talk> Air<T> {
    fn new(talk: T, info: DeviceInfo, by_air: bool, cabled: &'static AtomicBool) -> Self {
        Self {
            talk,
            info,
            by_air,
            cabled,
            state: State::Stopped,
            missing: false,
            known: false,
            pause: TRY_AGAIN,
            frame: None,
            shown: None,
            clock: Clock::default(),
        }
    }

    fn enter(&mut self, state: State) {
        self.state = state;
        if !self.by_air {
            self.cabled.store(state == State::Lit, Ordering::Relaxed);
        }
    }

    /// Candela lights it on its cable (section 16.1, "use the cable").
    fn on_its_cable(&self) -> bool {
        self.by_air && self.cabled.load(Ordering::Relaxed)
    }

    fn tries(&self) -> usize {
        if self.missing { 1 } else { TRIES }
    }

    /// Runs Start when it is due, then sends the latest frame if the device doesn't
    /// show it.
    fn push(&mut self) -> DeviceResult<()> {
        if self.state == State::Stopped {
            return Ok(());
        }
        if self.on_its_cable() {
            // Started again once it is off the cable.
            self.enter(State::Waiting(self.clock.now()));
            self.shown = None;
            return Ok(());
        }
        if let State::Waiting(until) = self.state {
            if self.clock.now() < until {
                return Ok(());
            }
            let said = self.talk.start(self.tries());
            if !self.heard(said)? {
                return Ok(());
            }
        }
        if self.shown != self.frame
            && let Some(frame) = &self.frame
        {
            self.shown = None;
            let said = self.talk.frame(frame);
            if self.heard(said)? {
                self.shown.clone_from(&self.frame);
            }
        }
        Ok(())
    }

    /// Takes in whether the device was there. By air a message that fails says only
    /// that the receiver doesn't reach it.
    fn heard(&mut self, said: DeviceResult<bool>) -> DeviceResult<bool> {
        let there = match said {
            Err(e @ (DeviceError::Io(_) | DeviceError::Timeout)) if self.by_air => {
                tracing::debug!("{}: {e}", self.info.name);
                false
            }
            Ok(false) if !self.by_air => {
                return Err(DeviceError::Protocol("no answer, or a refusal".into()));
            }
            said => said?,
        };
        if there {
            if self.missing {
                tracing::info!("{}: it answers again", self.info.name);
            }
            self.known = true;
            self.enter(State::Lit);
        } else {
            if !self.missing {
                tracing::info!(
                    "{}: no answer, probably asleep or off; it gets no colours until it answers",
                    self.info.name
                );
            }
            let mut pause = TRY_AGAIN;
            if !self.known {
                pause = self.pause;
                self.pause = (2 * pause).min(TRY_AGAIN_MAX);
            }
            self.enter(State::Waiting(self.clock.now() + pause));
            self.shown = None;
        }
        self.missing = !there;
        Ok(there)
    }
}

impl<T: Talk> Device for Air<T> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        self.talk.zones()
    }

    fn capabilities(&self) -> Capabilities {
        T::NOTES.iter().fold(
            Capabilities::live(T::FPS).with_keepalive(KEEPALIVE),
            |caps, &note| caps.with_note(note),
        )
    }

    /// By air a device that doesn't answer is no failure: it gets its colours when it
    /// does.
    fn start(&mut self) -> DeviceResult<()> {
        self.frame = None;
        self.shown = None;
        self.missing = false;
        self.pause = TRY_AGAIN;
        self.enter(State::Waiting(self.clock.now()));
        self.push()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let n = self.total_leds();
        if colors.len() != n {
            return Err(DeviceError::Protocol(format!(
                "expected {n} colours, got {}",
                colors.len()
            )));
        }
        self.frame = Some(colors.to_vec());
        self.push()
    }

    /// Tries Start again when it is due; a device that is lit needs nothing.
    fn keepalive(&mut self) -> DeviceResult<()> {
        self.push()
    }

    fn resend(&self) -> Resend {
        if self.by_air {
            Resend::SLOW
        } else {
            Resend::DEFAULT
        }
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn options(&self) -> Vec<DeviceOption> {
        self.talk.options()
    }

    /// The only options there are change the LEDs: the next frame is another one.
    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        self.talk.set_option(key, value)?;
        self.frame = None;
        self.shown = None;
        Ok(())
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none("What it shows without Candela isn't known yet.")
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let tries = self.tries();
        self.enter(State::Stopped);
        self.missing = false;
        if self.on_its_cable() {
            return Ok(());
        }
        match self.talk.stop(tries) {
            // Nobody there to hear it.
            Err(DeviceError::Io(_) | DeviceError::Timeout) if self.by_air => Ok(()),
            said => said,
        }
    }
}

impl<T: Talk> Drop for Air<T> {
    fn drop(&mut self) {
        self.enter(State::Stopped);
    }
}

/// The entry for these real USB ids, if they are one of the four.
pub(super) fn find(vid: u16, pid: u16) -> Option<&'static SupportedDevice> {
    ENTRIES.iter().find(|e| (e.vid, e.pid) == (vid, Some(pid)))
}

/// Opens one of the four on the collection its entry names. Nothing is sent yet.
pub(super) fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let left_alone =
        |why: String| format!("{VENDOR} {}: {why}; Candela leaves it alone", entry.name);
    // Also when a device rule handed over another collection of it.
    let (page, usage) = (info.usage_page(), info.usage());
    if (Some(info.interface_number()), Some(page), Some(usage))
        != (entry.interface, entry.usage_page, entry.usage)
    {
        return Err(left_alone(format!(
            "interface {} ({page:04x}:{usage:04x}) isn't the one that takes its colours",
            info.interface_number()
        )));
    }
    if super::has_lamp_array(api, info) {
        return Err(left_alone("it speaks LampArray (Dynamic Lighting)".into()));
    }
    let io = hid_util::open_device(api, info)?;
    check_reports(&report_descriptor(&io)?).map_err(left_alone)?;
    let pid = info.product_id();
    let by_air = matches!(pid, MINI_RECEIVER | KONE_RECEIVER);
    let about = |kind| {
        let id = hid_util::device_id(DRIVER, info);
        describe(info, id, (VENDOR, entry.name), kind, DRIVER)
    };
    if matches!(pid, KONE_CABLE | KONE_RECEIVER) {
        let talk = kone::Kone::new(io);
        let info = about(DeviceKind::Mouse);
        return Ok(Box::new(Air::new(talk, info, by_air, &kone::CABLED)));
    }
    let commands = mini::command_collection(api, info).ok_or_else(|| {
        left_alone("no collection of it takes its commands (or it may not be opened)".into())
    })?;
    let talk = mini::Mini::new(commands, io);
    let info = about(DeviceKind::Keyboard);
    Ok(Box::new(Air::new(talk, info, by_air, &mini::CABLED)))
}

/// 64 bytes both ways without a report id (sections 3 and 16.2).
fn check_reports(desc: &[u8]) -> Result<(), String> {
    let lens = [Kind::Output, Kind::Input].map(|k| report_len(desc, k, 0));
    if lens == [Some(LEN + 1); 2] {
        Ok(())
    } else {
        Err(format!("its reports ({lens:?}) aren't the ones described"))
    }
}

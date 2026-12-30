//! The wired Cloud Alpha S control box (section 7.2): its status (sidetone,
//! microphone mute, the game/chat balance) and the sidetone toggle.
//!
//! The box answers by holding a reply that is fetched as input report 06, and
//! refuses every request until it is fetched (section 5): so every reply is
//! fetched before the next request, and a refused write is answered with a
//! fetch and a retry. The toggle flips the state, so it goes out only right
//! after a status read shows the state is not the one wanted.

use super::protocol::{self, AlphaSStatus};
use super::{
    Changes, Clock, KEY_SIDETONE, Meta, NOTE_EXPERIMENTAL, NOTE_NGENUITY, NOTE_RULE, PAUSED,
    RULE_NO_SETTINGS, Timing, checked, device_info, flag, key_of, pause, reading, sidetone_option,
};
use crate::hid_util::{HidIo, classify};
use candela_core::sensor::{SensorKind, SensorReading};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceOption, DeviceResult, OutputMode, Resend,
    Rgb, SleepLighting, ZoneInfo,
};
use serde_json::Value;
use std::time::Duration;

/// Fetches of one reply, at most (section 7.2).
const FETCHES: usize = 20;
/// Retries of a refused write (section 5).
const RETRIES: usize = 3;
/// The keepalive: the service calls it at half of this, to read the buttons'
/// reports and send the user's last change.
const TICK: Duration = Duration::from_millis(1000);
/// The most button reports read at once.
const MAX_DRAIN: usize = 32;

/// The Cloud Alpha S control box.
pub struct AlphaS<I: HidIo> {
    pub(crate) io: I,
    info: DeviceInfo,
    timing: Timing,
    clock: Clock,
    started: bool,
    status: Option<AlphaSStatus>,
    changes: Changes,
    /// Whether sidetone is offered and switched ([`Meta::settings`]).
    settings: bool,
}

impl<I: HidIo> AlphaS<I> {
    /// Opens the box behind `io` and reads its status (section 7.2, "Open").
    pub(crate) fn connect(io: I, meta: Meta, timing: Timing, clock: Clock) -> DeviceResult<Self> {
        let mut d = Self {
            io,
            settings: meta.settings,
            info: device_info(meta, "Cloud Alpha S"),
            timing,
            clock,
            started: false,
            status: None,
            changes: Changes::default(),
        };
        // A reply another program left waiting would block the box.
        d.fetch()?;
        d.read_status()?;
        Ok(d)
    }

    /// The only write: `p` must pass the allow-list. A refused write is
    /// answered with a fetch, which unblocks the box, and a retry.
    fn send(&mut self, p: &[u8]) -> DeviceResult<()> {
        protocol::alpha_s_allowed(p, self.settings)
            .map_err(|why| DeviceError::Protocol(format!("Candela refused to send it: {why}")))?;
        let mut tries = 0;
        loop {
            match self.io.write(p).map_err(classify) {
                Ok(_) => return Ok(()),
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                Err(e) if tries >= RETRIES => return Err(e),
                Err(_) => {
                    tries += 1;
                    self.fetch()?;
                    pause(self.timing.retry);
                }
            }
        }
    }

    /// Fetches input report 06; `None` if the box had nothing.
    fn fetch(&mut self) -> DeviceResult<Option<Vec<u8>>> {
        let mut buf = vec![0u8; protocol::LEN_64];
        buf[0] = protocol::ALPHA_S_REPORT;
        match self.io.get_input_report(&mut buf).map_err(classify) {
            Ok(n) => {
                buf.truncate(n);
                Ok(Some(buf))
            }
            Err(DeviceError::Timeout) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Sends a request and fetches its reply: first after a short wait, then
    /// again and again until one answers it.
    fn request(&mut self, param: u8) -> DeviceResult<Option<Vec<u8>>> {
        let p = protocol::alpha_s_request(param);
        self.send(&p)?;
        pause(self.timing.first_fetch);
        for _ in 0..FETCHES {
            if let Some(r) = self.fetch()?
                && protocol::alpha_s_answers(&r, &p)
            {
                return Ok(Some(r));
            }
            pause(self.timing.fetch_every);
        }
        Ok(None)
    }

    fn read_status(&mut self) -> DeviceResult<Option<AlphaSStatus>> {
        let status = self
            .request(protocol::ALPHA_S_STATUS)?
            .and_then(|r| protocol::alpha_s_status(&r));
        if status.is_none() {
            tracing::debug!("{}: no status from the box", self.info.name);
        }
        self.status = status;
        Ok(status)
    }

    /// Sidetone on or off (section 7.2, "The user changes sidetone").
    fn set_sidetone(&mut self, on: bool) -> DeviceResult<()> {
        let before = self.read_status()?.ok_or_else(|| {
            DeviceError::Protocol("the box didn't report its status; nothing was sent".into())
        })?;
        if before.sidetone == on {
            return Ok(());
        }
        self.request(protocol::ALPHA_S_TOGGLE_SIDETONE)?;
        match self.read_status()? {
            Some(after) if after.sidetone == on => Ok(()),
            // Never toggled again: a wrong guess would flip it back.
            _ => Err(DeviceError::Protocol(
                "the box didn't switch its sidetone; Candela shows what it reports".into(),
            )),
        }
    }

    fn flush(&mut self) -> DeviceResult<()> {
        for (_, v) in self.changes.due(self.clock.now()) {
            if let Some(on) = v.as_bool() {
                self.set_sidetone(on)?;
            }
        }
        Ok(())
    }

    /// Reads the buttons' reports, which arrive by themselves; any of them means
    /// the status changed, and it is read again. (Their mute flags aren't
    /// described bit by bit, question 17, so the status read is what counts.)
    fn listen(&mut self) -> DeviceResult<()> {
        let mut pressed = false;
        let mut buf = [0u8; protocol::LEN_64];
        for _ in 0..MAX_DRAIN {
            match self.io.read_timeout(&mut buf, 0).map_err(classify) {
                Ok(n) if n > 0 => pressed |= buf[0] == protocol::ALPHA_S_BUTTONS,
                Ok(_) | Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e),
            }
        }
        if pressed {
            self.read_status()?;
        }
        Ok(())
    }
}

impl<I: HidIo> Device for AlphaS<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }

    fn capabilities(&self) -> Capabilities {
        let caps = Capabilities {
            output: OutputMode::EffectsOnly,
            keepalive_ms: None,
            notes: Vec::new(),
        }
        .with_keepalive(TICK)
        .with_note(NOTE_EXPERIMENTAL)
        .with_note(
            "No lighting. Shows the microphone's mute and the game/chat balance, which only the \
             box's buttons change, and switches sidetone when you change it.",
        )
        .with_note(NOTE_NGENUITY);
        if self.settings { caps } else { caps.with_note(NOTE_RULE) }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.started = true;
        Ok(())
    }

    fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
        Ok(())
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        self.listen()?;
        self.flush()
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn options(&self) -> Vec<DeviceOption> {
        if !self.settings {
            return Vec::new();
        }
        vec![sidetone_option(self.status.map(|s| s.sidetone))]
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let key = key_of(key)
            .filter(|&k| k == KEY_SIDETONE)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = checked(key, value, None)?;
        if !self.settings {
            return Err(DeviceError::Unsupported(RULE_NO_SETTINGS.into()));
        }
        if !self.started {
            return Err(DeviceError::Unsupported(PAUSED.into()));
        }
        self.changes.put(key, value);
        self.flush()
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        self.read_status().map(|_| ())
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let Some(s) = self.status else {
            return Vec::new();
        };
        let info = &self.info;
        vec![
            flag(info, "mic_muted", "Microphone muted", s.muted),
            reading(
                info,
                "chat_mix",
                SensorKind::Other,
                "Game/chat balance (−8 game, +8 chat)",
                f64::from(s.balance()),
            ),
        ]
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none("Candela drives no lighting on this headset.")
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.started = false;
        self.changes.clear();
        Ok(())
    }
}

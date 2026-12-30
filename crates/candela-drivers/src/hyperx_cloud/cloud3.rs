//! The wired Cloud III (section 7.3): sidetone on/off and its level, over
//! feature report 20.
//!
//! Both settings are read back from the headset (a read command, half a
//! second's wait, then the feature report) and written only when the user
//! changes them. The save command (87), which keeps the level in the headset's
//! memory, is never sent, so a level set here lasts until the headset loses
//! power (section 7.3).

use super::protocol;
use super::{
    Changes, Clock, KEY_LEVEL, KEY_SIDETONE, Meta, NOTE_EXPERIMENTAL, NOTE_NGENUITY, NOTE_RULE,
    PAUSED, RULE_NO_SETTINGS, Timing, checked, device_info, key_of, level_option, pause,
    sidetone_option,
};
use crate::hid_util::{HidIo, classify};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceOption, DeviceResult, OutputMode, Resend,
    Rgb, SleepLighting, ZoneInfo,
};
use serde_json::Value;
use std::time::Duration;

/// The level steps Candela shows: 0 for 0xC4 to 54 for 0xFA.
const LEVEL_STEPS: u8 = protocol::CLOUD3_LEVEL_MAX - protocol::CLOUD3_LEVEL_MIN;
/// The keepalive, for a slider's last value only.
const TICK: Duration = Duration::from_millis(1000);

/// The wired Cloud III.
pub struct Cloud3<I: HidIo> {
    pub(crate) io: I,
    info: DeviceInfo,
    timing: Timing,
    clock: Clock,
    started: bool,
    sidetone: Option<bool>,
    /// The level on the wire, 0xC4 to 0xFA.
    level: Option<u8>,
    changes: Changes,
    /// Whether the two settings are offered and written ([`Meta::settings`]).
    settings: bool,
}

impl<I: HidIo> Cloud3<I> {
    /// Opens the headset behind `io` and reads its two settings.
    pub(crate) fn connect(io: I, meta: Meta, timing: Timing, clock: Clock) -> DeviceResult<Self> {
        let mut d = Self {
            io,
            settings: meta.settings,
            info: device_info(meta, "Cloud III"),
            timing,
            clock,
            started: false,
            sidetone: None,
            level: None,
            changes: Changes::default(),
        };
        d.read_all()?;
        Ok(d)
    }

    /// The only write: `p` must pass the allow-list.
    fn send(&mut self, p: &[u8]) -> DeviceResult<()> {
        protocol::cloud3_allowed(p, self.settings)
            .map_err(|why| DeviceError::Protocol(format!("Candela refused to send it: {why}")))?;
        self.io.send_feature_report(p).map_err(classify)
    }

    /// One read: the command, the wait, then the answer's value.
    fn read(&mut self, cmd: u8) -> DeviceResult<Option<u8>> {
        self.send(&protocol::cloud3_read(cmd))?;
        pause(self.timing.read_wait);
        let mut buf = vec![0u8; protocol::LEN_62];
        buf[0] = protocol::CLOUD3_REPORT;
        match self.io.get_feature_report(&mut buf).map_err(classify) {
            Ok(n) => Ok(protocol::cloud3_value(&buf[..n.min(buf.len())])),
            Err(DeviceError::Timeout) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn read_all(&mut self) -> DeviceResult<()> {
        self.sidetone = match self.read(protocol::CLOUD3_READ_SIDETONE)? {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None,
        };
        // Outside the range: the headset holds no valid level; nothing is shown.
        self.level = self
            .read(protocol::CLOUD3_READ_LEVEL)?
            .filter(|v| (protocol::CLOUD3_LEVEL_MIN..=protocol::CLOUD3_LEVEL_MAX).contains(v));
        Ok(())
    }

    /// Sends the user's changes that are due, each as it is (no read-back).
    fn flush(&mut self) -> DeviceResult<()> {
        for (key, v) in self.changes.due(self.clock.now()) {
            match key {
                KEY_SIDETONE => {
                    let on = v.as_bool().unwrap_or(false);
                    self.send(&protocol::cloud3_set_sidetone(on))?;
                    self.sidetone = Some(on);
                }
                _ => {
                    let step = v.as_u64().unwrap_or(0).min(u64::from(LEVEL_STEPS)) as u8;
                    let raw = protocol::CLOUD3_LEVEL_MIN + step;
                    let p = protocol::cloud3_set_level(raw)
                        .ok_or_else(|| DeviceError::Unsupported(format!("invalid level {step}")))?;
                    self.send(&p)?;
                    self.level = Some(raw);
                }
            }
        }
        Ok(())
    }
}

impl<I: HidIo> Device for Cloud3<I> {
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
            "No lighting. Sidetone and its level are changed only when you change them; the \
             headset forgets them when it loses power. The microphone mute and volume are \
             switches in the cable that Candela can't see.",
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
        self.flush()
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn options(&self) -> Vec<DeviceOption> {
        if !self.settings {
            return Vec::new();
        }
        vec![
            sidetone_option(self.sidetone),
            level_option(
                LEVEL_STEPS,
                "How loud you hear your own voice, 0 (quietest, as far as is known) to 54.",
                self.level.map(|raw| raw - protocol::CLOUD3_LEVEL_MIN),
            ),
        ]
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let key = key_of(key).ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = checked(key, value, Some(LEVEL_STEPS))?;
        if !self.settings {
            return Err(DeviceError::Unsupported(RULE_NO_SETTINGS.into()));
        }
        if !self.started {
            return Err(DeviceError::Unsupported(PAUSED.into()));
        }
        debug_assert!(key == KEY_SIDETONE || key == KEY_LEVEL);
        self.changes.put(key, value);
        self.flush()
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        self.read_all()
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

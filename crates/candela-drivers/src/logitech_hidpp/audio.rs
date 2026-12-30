//! A headset's own settings over HID++ 2.0, from
//! `docs/protocols/logitech-headsets.md` (section numbers in this file are that
//! description's): sidetone (0x8300) and the auto power-off timer (0x1F20,
//! version 2 on), which the headset may keep, and the equaliser (0x8310), read and
//! shown, never written.
//!
//! Sidetone and the timer are `on_device` options: read at open, when the headset
//! comes back and when the user opens the settings; written only when the user
//! changes them. Whether a write reaches the headset's memory is unknown (sections
//! 1 and 7, open questions 1 and 2), so writes stay few: a change goes out once it
//! has stood for [`SETTLE`], and only its last value. The service's periodic calls
//! (frames and keepalives, at least twice a second while Candela drives the
//! headset) send it. While the headset is off, or Candela is paused, the change
//! waits for it; the user is told so.

use super::Features;
use super::bus::{Bus, Fail};
use super::protocol::{self, CORDED, audio, feature};
use crate::hid_util::HidIo;
use candela_core::{DeviceError, DeviceOption, DeviceResult, OPTION_GROUP_AUDIO};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Option keys.
pub(super) const OPT_SIDETONE: &str = "sidetone";
pub(super) const OPT_AUTO_OFF: &str = "auto_off";

/// How long a change must stand, untouched, before it goes out.
pub(super) const SETTLE: Duration = Duration::from_millis(500);

/// What a reset sets. No source gives the factory sidetone (question 13): none.
const LEVEL_RESET: f64 = 0.0;

/// The timer a reset sets, by product id: Logitech's default where it publishes one
/// (G933 and G935, G533), else the 30 minutes a G733 dump shows (section 13,
/// packet 12).
fn timer_reset(pid: u16) -> u8 {
    match pid {
        0x0A5B | 0x0A87 => 15,
        0x0A66 => 5,
        _ => 30,
    }
}

/// The G733's product ids: it keeps its sidetone level over a power cycle but
/// plays no sidetone until the level is set again (section 7).
const SILENT_AFTER_POWER_ON: [u16; 4] = [0x0AB5, 0x0AB6, 0x0AFE, 0x0B1F];

/// The two settings Candela writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setting {
    Sidetone,
    Timer,
}

/// A change the user made that hasn't gone out yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pending {
    value: u8,
    /// When the user last changed it.
    at: Instant,
}

/// The equaliser as read (section 4.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Equaliser {
    /// Version 0 reads the stored set, its only one; later versions the active one.
    pub stored: bool,
    /// Frequency in Hz and gain in dB, band 0 first.
    pub bands: Vec<(u16, i8)>,
}

/// What a read brought back.
enum Answer {
    Reply(Vec<u8>),
    /// A HID++ error other than 5 (off) and 6 (stale index), already logged.
    Refused(u8),
}

/// A read for a headset feature. Error 5 (the receiver answering for a headset
/// that is off), error 6 (a stale index) and no reply go to the caller.
fn ask<I: HidIo>(bus: &mut Bus<I>, q: &[u8]) -> Result<Answer, Fail> {
    match bus.request(q) {
        Ok(r) => Ok(Answer::Reply(r)),
        Err(Fail::Error2(c @ (5 | 6))) => Err(Fail::Error2(c)),
        Err(Fail::Error2(c)) => {
            tracing::info!(
                "headset: {} answered {}",
                protocol::hex(&q[..5]),
                protocol::error_text(c)
            );
            Ok(Answer::Refused(c))
        }
        Err(e) => Err(e),
    }
}

/// One headset's audio features and settings.
#[derive(Debug, Default)]
pub(super) struct Audio {
    /// The product id, for the G733's note.
    pid: u16,
    /// 0x8300's index, on version 0 or 1.
    sidetone: Option<u8>,
    /// 0x8310's index and version, on versions 0 to 2.
    equaliser: Option<(u8, u8)>,
    /// 0x1F20's index, when its version has the timer (2 on).
    timer: Option<u8>,
    /// What the headset said; `None` before it is read and while it is off.
    level: Option<u8>,
    minutes: Option<u8>,
    bands: Option<Equaliser>,
    /// A timer value the headset reported outside section 1's choices: offered
    /// beside them while the device stays open, so the user can go back to it
    /// (the gate lets it out for the same reason).
    odd_minutes: Option<u8>,
    /// The user's changes that haven't gone out.
    level_wanted: Option<Pending>,
    minutes_wanted: Option<Pending>,
    /// A 0x8300 event came: the level is read again.
    reread: bool,
}

impl Audio {
    pub(super) fn new(pid: u16) -> Self {
        Self {
            pid,
            ..Self::default()
        }
    }

    /// Takes the indexes from the features looked up, on the versions sections 4.2
    /// to 4.4 describe only.
    pub(super) fn found(&mut self, f: &Features) {
        self.sidetone = f
            .get(feature::SIDETONE)
            .filter(|(_, v)| audio::SIDETONE_VERSIONS.contains(v))
            .map(|(i, _)| i);
        self.equaliser = f
            .get(feature::EQUALISER)
            .filter(|&(_, v)| v <= audio::EQ_VERSION_MAX);
        self.timer = f
            .get(feature::HEADSET_BATTERY)
            .filter(|&(_, v)| v >= audio::TIMER_FROM)
            .map(|(i, _)| i);
    }

    /// Whether it has anything to show or set.
    pub(super) fn any(&self) -> bool {
        self.sidetone.is_some() || self.timer.is_some() || self.equaliser.is_some()
    }

    /// Reads the level, the timer and the equaliser (section 7, "Open", step 5, and
    /// "Headset comes back"). Error 5 and no reply go to the caller: the headset is
    /// off.
    pub(super) fn read<I: HidIo>(&mut self, bus: &mut Bus<I>) -> Result<(), Fail> {
        self.read_level(bus)?;
        if let Some(index) = self.timer {
            let q = protocol::request(CORDED, index, audio::READ_TIMER, &[]);
            self.minutes = match ask(bus, &q)? {
                Answer::Reply(r) => Some(r[4]),
                Answer::Refused(c) => {
                    if c == 7 {
                        // The function is missing on this version: no timer.
                        self.timer = None;
                    }
                    None
                }
            };
            if let Some(m) = self.minutes.filter(|m| !audio::TIMER_CHOICES.contains(m)) {
                // Section 10: a value outside the choices is added to them, so the
                // current value shows.
                self.odd_minutes = Some(m);
                bus.gate.timer_read(CORDED, m);
            }
        }
        if let Some((index, version)) = self.equaliser {
            self.bands = read_equaliser(bus, index, version)?;
        }
        Ok(())
    }

    /// 0x8300 function 0.
    fn read_level<I: HidIo>(&mut self, bus: &mut Bus<I>) -> Result<(), Fail> {
        self.reread = false;
        let Some(index) = self.sidetone else {
            return Ok(());
        };
        let q = protocol::request(CORDED, index, audio::READ_LEVEL, &[]);
        self.level = match ask(bus, &q)? {
            Answer::Reply(r) => Some(r[4].min(audio::LEVEL_MAX)),
            Answer::Refused(c) => {
                if c == 7 {
                    self.sidetone = None;
                }
                None
            }
        };
        Ok(())
    }

    /// A 0x8300 event: the user changed sidetone on the headset (version 1 on,
    /// section 4.2). It is read again at the next tick.
    pub(super) fn sidetone_changed(&mut self) {
        self.reread = self.sidetone.is_some();
    }

    /// What a tick does: a level to read again, and with `send` (Candela drives
    /// the headset) the changes to send.
    pub(super) fn tick<I: HidIo>(&mut self, bus: &mut Bus<I>, send: bool) -> Result<(), Fail> {
        if self.reread {
            self.read_level(bus)?;
        }
        if send { self.flush(bus) } else { Ok(()) }
    }

    /// The headset went off: what it said is unknown now (section 7, "Headset
    /// switched off"). The user's changes wait for it.
    pub(super) fn off(&mut self) {
        self.level = None;
        self.minutes = None;
        self.bands = None;
        self.reread = false;
    }

    /// The timer choices, in minutes: section 1's, and a value read that is
    /// another (section 10).
    fn timer_values(&self) -> Vec<u8> {
        let mut v = audio::TIMER_CHOICES.to_vec();
        if let Some(m) = self.odd_minutes {
            v.push(m);
            v.sort_unstable();
        }
        v
    }

    /// The headset's options, in the "audio" group. `on`: the headset answers;
    /// while it is off its values are unknown (null).
    pub(super) fn options(&self, on: bool) -> Vec<DeviceOption> {
        let mine = |o: DeviceOption, value: Option<Value>| {
            o.in_group(OPTION_GROUP_AUDIO)
                .on_device(value.filter(|_| on))
        };
        let mut v = Vec::new();
        if self.sidetone.is_some() {
            let level = self.level_wanted.map(|p| p.value).or(self.level);
            v.push(mine(
                DeviceOption::number(
                    OPT_SIDETONE,
                    "Sidetone",
                    "How loudly you hear your own voice in the headset. Some headsets (the PRO X \
                     Wireless) play it only while an app has the microphone open, such as a voice \
                     chat or the system's input level meter. Kept by the headset or not is \
                     unknown, so Candela writes it only when you change it.",
                    (0.0, f64::from(audio::LEVEL_MAX), 1.0),
                    "%",
                    LEVEL_RESET,
                    LEVEL_RESET,
                ),
                level.map(|l| json!(l)),
            ));
        }
        if self.timer.is_some() {
            let labels: Vec<String> = self.timer_values().into_iter().map(minutes).collect();
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            let reset = minutes(timer_reset(self.pid));
            let now = self.minutes_wanted.map(|p| p.value).or(self.minutes);
            v.push(mine(
                DeviceOption::choice(
                    OPT_AUTO_OFF,
                    "Auto power-off",
                    "How long the headset waits, unused, before it switches itself off. \
                     Candela writes it only when you change it.",
                    &labels,
                    &reset,
                    &reset,
                ),
                now.map(|m| json!(minutes(m))),
            ));
        }
        v
    }

    /// Takes a change the user made (`value` already checked against the option):
    /// it goes out once it has stood for [`SETTLE`].
    pub(super) fn want(&mut self, key: &str, value: &Value, now: Instant) -> DeviceResult<()> {
        let bad = || DeviceError::Unsupported(format!("invalid value {value} for {key}"));
        match key {
            OPT_SIDETONE if self.sidetone.is_some() => {
                let level = value
                    .as_f64()
                    .map(|v| v.round().clamp(0.0, f64::from(audio::LEVEL_MAX)) as u8)
                    .ok_or_else(bad)?;
                self.level_wanted = Some(Pending {
                    value: level,
                    at: now,
                });
            }
            OPT_AUTO_OFF if self.timer.is_some() => {
                let m = value
                    .as_str()
                    .and_then(|s| self.timer_values().into_iter().find(|&m| minutes(m) == s))
                    .ok_or_else(bad)?;
                self.minutes_wanted = Some(Pending { value: m, at: now });
            }
            _ => return Err(DeviceError::Unsupported(format!("no option {key}"))),
        }
        Ok(())
    }

    /// Whether a change of the user's waits to go out.
    pub(super) fn waiting(&self) -> bool {
        self.level_wanted.is_some() || self.minutes_wanted.is_some()
    }

    /// Sends the changes that have stood for [`SETTLE`], one request each (section
    /// 7, "The user changes a setting"). Error 5, error 6 and no reply go to the
    /// caller, and the change waits: for the headset to come back, or for the
    /// features to be looked up again. Any other error drops it, as section 5 says
    /// (no retry), and the old value stays.
    fn flush<I: HidIo>(&mut self, bus: &mut Bus<I>) -> Result<(), Fail> {
        let now = bus.clock.now();
        for setting in [Setting::Sidetone, Setting::Timer] {
            let (wanted, index) = match setting {
                Setting::Sidetone => (self.level_wanted, self.sidetone),
                Setting::Timer => (self.minutes_wanted, self.timer),
            };
            let (Some(p), Some(index)) = (wanted, index) else {
                continue;
            };
            if now < p.at + SETTLE {
                continue;
            }
            let q = match setting {
                Setting::Sidetone => protocol::set_sidetone(index, p.value),
                Setting::Timer => protocol::set_timer(index, p.value),
            };
            let sent = match bus.request(&q) {
                Ok(r) => {
                    // Sections 4.2 and 4.4: the reply is matched by its first four
                    // bytes; a headset that echoes another value is logged.
                    if r[4] != p.value {
                        tracing::info!("headset: {setting:?} {} answered with {}", p.value, r[4]);
                    }
                    true
                }
                Err(e @ (Fail::Error2(5 | 6) | Fail::Timeout)) => return Err(e),
                Err(Fail::Error2(c)) => {
                    tracing::warn!(
                        "headset: {setting:?} {} refused ({}); the old value stays",
                        p.value,
                        protocol::error_text(c)
                    );
                    false
                }
                Err(Fail::Refused(why)) => {
                    tracing::error!("{why}");
                    false
                }
                Err(e) => return Err(e),
            };
            match setting {
                Setting::Sidetone => {
                    self.level_wanted = None;
                    if sent {
                        self.level = Some(p.value);
                    }
                }
                Setting::Timer => {
                    self.minutes_wanted = None;
                    if sent {
                        self.minutes = Some(p.value);
                    }
                }
            }
        }
        Ok(())
    }

    /// Notes for the user: the equaliser in use, and the G733's sidetone.
    pub(super) fn notes(&self, name: &str) -> Vec<String> {
        let mut notes = Vec::new();
        if let Some(eq) = &self.bands {
            let bands: Vec<String> = eq
                .bands
                .iter()
                .map(|&(hz, db)| match db {
                    0 => format!("{} 0 dB", frequency(hz)),
                    db => format!("{} {db:+} dB", frequency(hz)),
                })
                .collect();
            let which = if eq.stored {
                "stored on the headset"
            } else {
                "in use"
            };
            notes.push(format!(
                "{name}: equaliser {which}, read only (Candela doesn't change it): {}.",
                bands.join(", ")
            ));
        }
        if self.sidetone.is_some() && SILENT_AFTER_POWER_ON.contains(&self.pid) {
            notes.push(format!(
                "{name}: after it is switched on, the headset keeps its sidetone level but plays \
                 no sidetone until the level is set again. Move the Sidetone slider to bring it \
                 back."
            ));
        }
        notes
    }

    #[cfg(test)]
    pub(super) fn level(&self) -> Option<u8> {
        self.level
    }

    #[cfg(test)]
    pub(super) fn equaliser(&self) -> Option<&Equaliser> {
        self.bands.as_ref()
    }
}

/// 0x8310: information, the frequencies (seven per reply) and the gains, read at
/// offset 4 (section 4.3 and open question 11). `None` when the headset refuses a
/// part of it.
fn read_equaliser<I: HidIo>(
    bus: &mut Bus<I>,
    index: u8,
    version: u8,
) -> Result<Option<Equaliser>, Fail> {
    let info = protocol::request(CORDED, index, audio::EQ_INFO, &[]);
    let Answer::Reply(info) = ask(bus, &info)? else {
        return Ok(None);
    };
    let count = usize::from(info[4].min(audio::BANDS_MAX));
    if count == 0 {
        return Ok(None);
    }
    let mut hz: Vec<u16> = Vec::with_capacity(count);
    while hz.len() < count {
        let start = hz.len() as u8;
        let q = protocol::request(CORDED, index, audio::EQ_FREQUENCIES, &[start]);
        let Answer::Reply(r) = ask(bus, &q)? else {
            return Ok(None);
        };
        if r[4] != start {
            tracing::info!(
                "headset: equaliser frequencies from band {start} answered for {}",
                r[4]
            );
            return Ok(None);
        }
        let take = (count - hz.len()).min(7);
        hz.extend((0..take).map(|k| protocol::be16(&r, 5 + 2 * k)));
    }
    let Answer::Reply(g) = ask(bus, &protocol::read_gains(index, version))? else {
        return Ok(None);
    };
    let gains = g[4..4 + count].iter().map(|&b| b as i8);
    Ok(Some(Equaliser {
        stored: version == 0,
        bands: hz.into_iter().zip(gains).collect(),
    }))
}

/// "Never", "1 minute", "10 minutes".
fn minutes(m: u8) -> String {
    match m {
        0 => "Never".into(),
        1 => "1 minute".into(),
        m => format!("{m} minutes"),
    }
}

/// "125 Hz", "1 kHz", "16 kHz".
fn frequency(hz: u16) -> String {
    if hz >= 1000 && hz.is_multiple_of(1000) {
        format!("{} kHz", hz / 1000)
    } else if hz >= 1000 {
        format!("{:.1} kHz", f32::from(hz) / 1000.0)
    } else {
        format!("{hz} Hz")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_labels_read_back() {
        assert_eq!(minutes(0), "Never");
        assert_eq!(minutes(1), "1 minute");
        assert_eq!(minutes(30), "30 minutes");
        assert_eq!(frequency(32), "32 Hz");
        assert_eq!(frequency(1000), "1 kHz");
        assert_eq!(frequency(16000), "16 kHz");
        assert_eq!(frequency(2200), "2.2 kHz");
    }
}

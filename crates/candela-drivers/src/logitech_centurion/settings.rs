//! The settings the headset keeps itself (sections 1, 4.6 to 4.10 and 7):
//! sidetone, auto sleep, the mute light, voice prompts and battery protection.
//! Each is an `on_device` option: read when the headset comes back, written only
//! when the user changes it, once the change has stood for half a second, and
//! never with the value the headset already has.

use super::port::{Fail, Port};
use super::protocol::{SIDETONE_V1_TOP, SLEEP_CHOICES, feature};
use crate::hid_util::HidIo;
use candela_core::{DeviceError, DeviceOption, DeviceResult, OPTION_GROUP_AUDIO};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// How long a change must stand before it is written: only the last value of a
/// slider's run goes out (the lead's rule for settings a device keeps).
pub(super) const SETTLE: Duration = Duration::from_millis(500);
/// Writes at least this far apart (section 8).
const WRITE_GAP: Duration = Duration::from_millis(200);

/// One of the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Sidetone,
    Sleep,
    MuteLight,
    Prompts,
    Protection,
}

impl Kind {
    /// In the order they are offered and written: battery protection last, as
    /// the headset restarts after it.
    pub(super) const ALL: [Kind; 5] = [
        Kind::Sidetone,
        Kind::Sleep,
        Kind::MuteLight,
        Kind::Prompts,
        Kind::Protection,
    ];

    pub(super) fn key(self) -> &'static str {
        match self {
            Kind::Sidetone => "sidetone",
            Kind::Sleep => "auto_sleep",
            Kind::MuteLight => "mute_light",
            Kind::Prompts => "voice_prompts",
            Kind::Protection => "battery_protection",
        }
    }

    pub(super) fn feature(self) -> u16 {
        match self {
            Kind::Sidetone => feature::SIDETONE,
            Kind::Sleep => feature::SLEEP,
            Kind::MuteLight => feature::MUTE,
            Kind::Prompts => feature::PROMPTS,
            Kind::Protection => feature::PROTECTION,
        }
    }

    /// The feature versions whose layout section 4 gives. Auto sleep versions 2
    /// and 3 aren't offered: no headset with them was tested (section 4.7).
    pub(super) fn versions(self) -> &'static [u8] {
        match self {
            Kind::Sidetone => &[1, 2],
            Kind::Sleep => &[1, 4],
            Kind::MuteLight | Kind::Prompts => &[2],
            Kind::Protection => &[1],
        }
    }
}

/// "Never", "1 minute", "30 minutes".
fn minutes(m: u8) -> String {
    match m {
        0 => "Never".into(),
        1 => "1 minute".into(),
        m => format!("{m} minutes"),
    }
}

const VOICE: &str = "Voice prompts";
const TONES: &str = "Tones";

/// A change the user made, waiting to be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pending {
    value: u8,
    at: Instant,
}

/// One setting the headset has.
#[derive(Clone, Debug)]
struct Setting {
    kind: Kind,
    index: u8,
    version: u8,
    /// As last read or reported by the headset; `None` while it is away.
    read: Option<u8>,
    wanted: Option<Pending>,
}

/// The settings of one headset.
#[derive(Debug, Default)]
pub(super) struct Settings {
    list: Vec<Setting>,
    /// Sidetone's top level: 100 on version 1, read from version 2.
    top: u8,
    last_write: Option<Instant>,
}

impl Settings {
    /// Reads every setting the headset has (`found` gives the feature index and
    /// version of each it reported). A setting whose read fails is left out; the
    /// user's change waiting for one that stays is kept.
    pub(super) fn read_all<I: HidIo>(
        &mut self,
        port: &mut Port<I>,
        found: impl Fn(u16) -> Option<(u8, u8)>,
        name: &str,
    ) -> Result<(), Fail> {
        let mut list = Vec::new();
        for kind in Kind::ALL {
            let Some((index, version)) = found(kind.feature()) else {
                continue;
            };
            if !kind.versions().contains(&version) {
                tracing::info!(
                    "{name}: {} has version {version} of feature {:#06x}, which Candela doesn't \
                     know: left out",
                    kind.key(),
                    kind.feature()
                );
                continue;
            }
            let mut s = Setting {
                kind,
                index,
                version,
                read: None,
                wanted: self.pending(kind),
            };
            match self.read(port, &mut s) {
                Ok(()) => list.push(s),
                Err(e @ (Fail::Error(_) | Fail::Odd(_) | Fail::Refused(_))) => {
                    tracing::info!("{name}: reading {}: {e}; left out", kind.key());
                }
                Err(e) => return Err(e),
            }
        }
        self.list = list;
        Ok(())
    }

    fn pending(&self, kind: Kind) -> Option<Pending> {
        self.list.iter().find(|s| s.kind == kind)?.wanted
    }

    /// Reads one setting. A value outside what section 4 describes counts as an
    /// error: the setting is left out rather than shown wrong.
    fn read<I: HidIo>(&mut self, port: &mut Port<I>, s: &mut Setting) -> Result<(), Fail> {
        let odd = || {
            Fail::Odd(format!(
                "{} read outside what section 4 describes",
                s.kind.key()
            ))
        };
        let value = match (s.kind, s.version) {
            (Kind::Sidetone, 1) => {
                self.top = SIDETONE_V1_TOP;
                let d = port.headset(s.index, 0, &[])?;
                *d.get(2).filter(|l| **l <= self.top).ok_or_else(odd)?
            }
            (Kind::Sidetone, _) => {
                // Byte 1 of the range is the top level (`E8 09 0A` on a G522).
                let range = port.headset(s.index, 2, &[])?;
                self.top = *range
                    .get(1)
                    .filter(|t| (1..=100).contains(*t))
                    .ok_or_else(odd)?;
                let d = port.headset(s.index, 0, &[])?;
                *d.get(3).filter(|l| **l <= self.top).ok_or_else(odd)?
            }
            (Kind::Sleep, _) => *port.headset(s.index, 0, &[])?.first().ok_or_else(odd)?,
            (Kind::MuteLight, _) => *port
                .headset(s.index, 3, &[])?
                .first()
                .filter(|v| **v <= 1)
                .ok_or_else(odd)?,
            (Kind::Prompts, _) => *port
                .headset(s.index, 4, &[])?
                .get(1)
                .filter(|v| **v <= 1)
                .ok_or_else(odd)?,
            (Kind::Protection, _) => *port
                .headset(s.index, 0, &[])?
                .first()
                .filter(|v| **v <= 1)
                .ok_or_else(odd)?,
        };
        s.read = Some(value);
        Ok(())
    }

    /// The headset went away: its values are unknown until it is back.
    pub(super) fn away(&mut self) {
        for s in &mut self.list {
            s.read = None;
        }
    }

    pub(super) fn owns(&self, key: &str) -> bool {
        self.list.iter().any(|s| s.kind.key() == key)
    }

    /// The options, with the values read (or the user's change still waiting);
    /// `null` while the headset is away (`here` false).
    pub(super) fn options(&self, here: bool) -> Vec<DeviceOption> {
        self.list
            .iter()
            .map(|s| {
                let value = s.wanted.map(|p| p.value).or(s.read).filter(|_| here);
                option(s, self.top, value)
                    .in_group(OPTION_GROUP_AUDIO)
                    .on_device(value.map(|v| shown(s.kind, v)))
            })
            .collect()
    }

    /// The user's change, checked against its option: kept, and written once it
    /// has stood for [`SETTLE`].
    pub(super) fn want(&mut self, key: &str, value: &Value, now: Instant) -> DeviceResult<()> {
        let top = self.top;
        let s = self
            .list
            .iter_mut()
            .find(|s| s.kind.key() == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option(s, top, None).check(value)?;
        let bad = || DeviceError::Unsupported(format!("invalid value {value} for {key}"));
        let v = match s.kind {
            Kind::Sidetone => value.as_f64().map(|v| v.round() as u8).ok_or_else(bad)?,
            Kind::Sleep => sleep_values(s)
                .into_iter()
                .find(|m| value.as_str() == Some(minutes(*m).as_str()))
                .ok_or_else(bad)?,
            Kind::MuteLight | Kind::Protection => u8::from(value.as_bool().ok_or_else(bad)?),
            Kind::Prompts => u8::from(value.as_str() == Some(VOICE)),
        };
        s.wanted = Some(Pending { value: v, at: now });
        Ok(())
    }

    /// Writes the changes that have stood long enough, one at most, while the
    /// headset is here and Candela drives it (the caller checks both).
    pub(super) fn flush<I: HidIo>(
        &mut self,
        port: &mut Port<I>,
        now: Instant,
        name: &str,
    ) -> Result<(), Fail> {
        if self.last_write.is_some_and(|t| now < t + WRITE_GAP) {
            return Ok(());
        }
        let Some(i) = self
            .list
            .iter()
            .position(|s| s.read.is_some() && s.wanted.is_some_and(|p| now >= p.at + SETTLE))
        else {
            return Ok(());
        };
        let mut s = self.list[i].clone();
        let Some(Pending { value, .. }) = s.wanted else {
            return Ok(());
        };
        // Nothing to change: nothing goes out (battery protection would refuse it).
        if s.read == Some(value) {
            self.list[i].wanted = None;
            return Ok(());
        }
        let params = match (s.kind, s.version) {
            (Kind::Sidetone, 1) => vec![0x01, value],
            (Kind::Sidetone, _) => vec![0x01, 0xFF, value],
            (Kind::Sleep, 1) => vec![value],
            (Kind::Sleep, _) => {
                // Version 4: the two timers go back exactly as read just now. A
                // read that fails drops the change, as a refused write would.
                let d = match port.headset(s.index, 0, &[]) {
                    Ok(d) => d,
                    Err(e @ (Fail::Away | Fail::Io(_) | Fail::Timeout)) => return Err(e),
                    Err(e) => {
                        tracing::warn!("{name}: auto sleep not changed: {e}");
                        self.list[i].wanted = None;
                        return Ok(());
                    }
                };
                match d[..] {
                    [m, ..] if m == value => {
                        let s = &mut self.list[i];
                        s.read = Some(m);
                        s.wanted = None;
                        return Ok(());
                    }
                    [_, t1, t2, ..] => vec![value, t1, t2],
                    _ => {
                        tracing::info!("{name}: auto sleep read {d:02X?}: not written");
                        self.list[i].wanted = None;
                        return Ok(());
                    }
                }
            }
            (Kind::MuteLight, _) => vec![value],
            (Kind::Prompts, _) => vec![0x00, value],
            (Kind::Protection, _) => vec![value],
        };
        let function = match s.kind {
            Kind::MuteLight => 2,
            Kind::Prompts => 5,
            _ => 1,
        };
        self.last_write = Some(now);
        match port.headset(s.index, function, &params) {
            Ok(_) => {
                if s.kind == Kind::Protection {
                    tracing::info!("{name}: battery protection changed: the headset restarts");
                }
                s.read = Some(value);
                s.wanted = None;
                self.list[i] = s;
                Ok(())
            }
            // Gone: the change waits for the headset.
            Err(Fail::Away) => Err(Fail::Away),
            Err(Fail::Io(e)) => Err(Fail::Io(e)),
            Err(Fail::Timeout) => Err(Fail::Timeout),
            // Refused or an error: the old value stays, and shows.
            Err(e) => {
                tracing::warn!("{name}: {} not changed: {e}", s.kind.key());
                self.list[i].wanted = None;
                Ok(())
            }
        }
    }

    /// An event of the headset's feature at `index` (section 7, "Changes made on
    /// the headset"). Returns whether the setting must be read again: sidetone
    /// version 2 reports changes in a layout no source shows.
    pub(super) fn event(&mut self, index: u8, function: u8, data: &[u8]) -> bool {
        let Some(s) = self.list.iter_mut().find(|s| s.index == index) else {
            return false;
        };
        let value = match (s.kind, s.version, function) {
            // `01 00 level` after a set.
            (Kind::Sidetone, 1, 0) => data.get(2).copied().filter(|l| *l <= SIDETONE_V1_TOP),
            // Version 2's layout isn't described (question 15): read it again.
            (Kind::Sidetone, _, 0) => return s.read.is_some(),
            (Kind::Sleep, _, 0) => data.first().copied(),
            (Kind::MuteLight, _, 1) => data.first().copied().filter(|v| *v <= 1),
            _ => None,
        };
        if let Some(v) = value
            && s.read.is_some()
        {
            s.read = Some(v);
        }
        false
    }

    /// Reads sidetone again (after its version 2 event).
    pub(super) fn reread_sidetone<I: HidIo>(&mut self, port: &mut Port<I>) -> Result<(), Fail> {
        let Some(i) = self.list.iter().position(|s| s.kind == Kind::Sidetone) else {
            return Ok(());
        };
        let mut s = self.list[i].clone();
        match self.read(port, &mut s) {
            Ok(()) | Err(Fail::Error(_) | Fail::Odd(_)) => {
                self.list[i].read = s.read;
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
}

/// The auto sleep minutes offered: the usual ones, the value read and the user's
/// change, Never first.
fn sleep_values(s: &Setting) -> Vec<u8> {
    let mut v: Vec<u8> = SLEEP_CHOICES.to_vec();
    v.extend(s.read);
    v.extend(s.wanted.map(|p| p.value));
    v.sort_unstable();
    v.dedup();
    v
}

/// A value as its option shows it.
fn shown(kind: Kind, v: u8) -> Value {
    match kind {
        Kind::Sidetone => json!(v),
        Kind::Sleep => json!(minutes(v)),
        Kind::MuteLight | Kind::Protection => json!(v == 1),
        Kind::Prompts => json!(if v == 1 { VOICE } else { TONES }),
    }
}

/// The option of `s`, its value set by the caller.
///
/// The defaults (what the page's reset button asks for) are Candela's own choice:
/// no source gives the headsets' factory values (question 16 of the
/// description). They are what the G522 of the description's captures read: no
/// sidetone, 30 minutes, the mute light on, voice prompts, battery protection on.
fn option(s: &Setting, top: u8, value: Option<u8>) -> DeviceOption {
    let v = value.unwrap_or(0);
    match s.kind {
        Kind::Sidetone => {
            let unit = if s.version == 1 { "%" } else { "" };
            DeviceOption::number(
                s.kind.key(),
                "Sidetone",
                "How loudly you hear your own voice in the headset. You hear it only while a \
                 program has the microphone open, such as a voice chat or the system's input \
                 level meter. The headset keeps it; Candela writes it only when you change it.",
                (0.0, f64::from(top), 1.0),
                unit,
                f64::from(v),
                0.0,
            )
        }
        Kind::Sleep => {
            let labels: Vec<String> = sleep_values(s).into_iter().map(minutes).collect();
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            let now = minutes(v);
            DeviceOption::choice(
                s.kind.key(),
                "Auto sleep",
                "How long the headset waits, unused, before it switches itself off. The headset \
                 keeps it; Candela writes it only when you change it.",
                &labels,
                &now,
                &minutes(30),
            )
        }
        Kind::MuteLight => DeviceOption::boolean(
            s.kind.key(),
            "Mute light",
            "The headset's mute light (\"Mic LED\" in Logitech's app). It switches the light \
             only: the microphone is muted with the headset's button. The headset keeps it; \
             Candela writes it only when you change it.",
            v == 1,
            true,
        ),
        Kind::Prompts => DeviceOption::choice(
            s.kind.key(),
            "Voice prompts",
            "Whether the headset's prompts are spoken or plain tones. The mute and unmute \
             sounds play either way. The headset keeps it; Candela writes it only when you \
             change it.",
            &[VOICE, TONES],
            if v == 1 { VOICE } else { TONES },
            VOICE,
        ),
        Kind::Protection => DeviceOption::boolean(
            s.kind.key(),
            "Battery protection",
            "Logitech's battery protection; what it changes isn't documented. The headset \
             restarts when it changes, and is gone for about two seconds. The headset keeps it; \
             Candela writes it only when you change it.",
            v == 1,
            true,
        ),
    }
}

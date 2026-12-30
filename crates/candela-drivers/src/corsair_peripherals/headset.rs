//! What `docs/protocols/corsair-headsets.md` adds for the headsets (its section
//! numbers below, unless `corsair-peripherals.md` is named): the reply layout of
//! the headsets on the newer protocol (3.2), their notifications (4.3), the
//! Virtuoso RGB Wireless XT's sidetone and auto-off timer (1.3, 6.2, 7.5), the
//! lighting choice that decides whether Candela takes software mode (question 6),
//! and the status sensors (10.2). The messages go out through `newer.rs` and
//! `void.rs`; everything here only builds and reads them.

use super::gate::{AUTO_OFF_MAX, MINUTE_MS, XT_SETTINGS};
use candela_core::{
    DeviceError, DeviceOption, DeviceResult, OPTION_GROUP_AUDIO, OPTION_GROUP_LIGHTING, SensorKind,
    SensorReading,
};
use serde_json::{Value, json};

/// Input report ids of a headset on the newer protocol (3.2): replies and
/// notifications.
pub(super) const REPLY: u8 = 0x01;
pub(super) const NOTIFICATION: u8 = 0x03;
/// Notification kind 01: a property changed (4.3). Kind 02, a button, is left
/// alone: Candela doesn't act on the headset's buttons.
const CHANGED: u8 = 0x01;
/// Reply sources (3.2): the device Candela opened answering for itself, or the
/// headset behind a receiver through it.
const ITSELF: u8 = 0x00;
const RELAYED: u8 = 0x01;
/// The prefix of the device Candela opened itself (3.2).
const OPENED: u8 = 0x08;

// Properties (4.2).
const LEVEL: u8 = 0x0F;
const STATE: u8 = 0x10;
const PRESENT: u8 = 0x36;
pub(super) const SIDETONE: u8 = 0x46;
pub(super) const SIDETONE_LEVEL: u8 = 0x47;
pub(super) const AUTO_OFF: u8 = 0x0D;
pub(super) const AUTO_OFF_TIME: u8 = 0x0E;

/// Status 09 (section 5): a write refused, as the headset wasn't in software
/// mode.
pub(super) const REFUSED: u8 = 0x09;

/// The reply to a request with `prefix` and `command`, in the layout 3.2 gives
/// for headsets: input report 01, `01 ss cc st w0 w1 w2 w3`. Its status and the
/// bytes from the value on, or `None` when `report` is something else. Behind a
/// receiver the source must fit the prefix (00 for the receiver itself, 01 for
/// the headset), so a late answer of the receiver is never taken for the
/// headset's; on a cable either is taken, as no source says which the SE gives
/// for 09 (headsets question 15).
pub(super) fn reply(
    report: &[u8],
    prefix: u8,
    command: u8,
    receiver: bool,
) -> Option<(u8, Vec<u8>)> {
    if report.len() < 4 || report[0] != REPLY || report[2] != command {
        return None;
    }
    let source_fits = match (receiver, report[1]) {
        (true, ITSELF) => prefix == OPENED,
        (true, RELAYED) => prefix != OPENED,
        (false, ITSELF | RELAYED) => true,
        _ => false,
    };
    source_fits.then(|| (report[3], report[4..].to_vec()))
}

/// What a notification says (4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Notice {
    /// The receiver's headset is there (`true`) or gone.
    Present(bool),
    /// The headset's battery, 0 to 1000.
    Level(u32),
    /// Its charge state (property 10).
    Charge(u32),
    /// Its microphone is muted (`true`) or live.
    Muted(bool),
}

/// The notification in input report `report` (`03 ss kk rr 00 w0 w1 …`, 4.3), for
/// a headset whose mute property is `mute`; `None` for anything else.
pub(super) fn notice(report: &[u8], mute: Option<u8>) -> Option<Notice> {
    if report.len() < 6 || report[0] != NOTIFICATION || report[2] != CHANGED || report[4] != 0 {
        return None;
    }
    let value = report[5];
    match report[3] {
        PRESENT if report[1] == ITSELF => match value {
            0x02 => Some(Notice::Present(true)),
            0x00 => Some(Notice::Present(false)),
            _ => None,
        },
        LEVEL if report.len() >= 7 => Some(Notice::Level(u32::from(u16::from_le_bytes([
            value, report[6],
        ])))),
        STATE => Some(Notice::Charge(u32::from(value))),
        p if Some(p) == mute => match value {
            0x00 => Some(Notice::Muted(false)),
            0x01 => Some(Notice::Muted(true)),
            _ => None,
        },
        _ => None,
    }
}

/// A battery value worth keeping (7.3 step 6): 0 and anything above 1000 may be
/// a stale reply to another request.
pub(super) fn plausible_level(level: u32) -> bool {
    (1..=1000).contains(&level)
}

// ---- The lighting choice (question 6) ----

pub(super) const OPT_MODE: &str = "mode";
/// The headset keeps its own lighting, and Candela leaves it in hardware mode.
pub(super) const OWN_LIGHTING: &str = "Headset's own lighting";
/// Candela lights it (the website recognises the choice by "Candela").
pub(super) const CANDELA: &str = "Candela colours";
const MODE_HELP: &str = "Candela colours: Candela lights the headset. While it does, the headset's \
    mute button doesn't mute the microphone: the headset leaves that to the computer, and Candela \
    doesn't do it yet. The headset's own lighting, the default, keeps the button working.";

/// The choice between the headset's own lighting and Candela's colours, in its
/// Lighting menu: Candela takes the headset's software mode only while the user
/// chose its colours, as software mode switches the mute button off (7.2, 7.8).
pub(super) fn lighting_option(candela: bool) -> DeviceOption {
    let value = if candela { CANDELA } else { OWN_LIGHTING };
    DeviceOption::choice(
        OPT_MODE,
        "Lighting",
        MODE_HELP,
        &[OWN_LIGHTING, CANDELA],
        value,
        OWN_LIGHTING,
    )
    .in_group(OPTION_GROUP_LIGHTING)
}

/// Whether `value` chooses Candela's colours.
pub(super) fn chooses_candela(value: &Value) -> DeviceResult<bool> {
    let checked = lighting_option(false).check(value)?;
    Ok(checked.as_str() == Some(CANDELA))
}

// ---- The XT's settings (1.3, 6.2, 7.5) ----

pub(super) const OPT_SIDETONE: &str = "sidetone";
pub(super) const OPT_SIDETONE_LEVEL: &str = "sidetone_level";
pub(super) const OPT_AUTO_OFF: &str = "auto_off";

/// What `set_option` says while the headset is off or out of range (the project
/// lead's rule for every headset).
pub(super) const AWAY: &str =
    "The headset is off or out of range: Candela sends this when it is back";
/// A reset asks for a default no source gives (headsets question 14).
const NO_DEFAULT: &str = "The headset's own default for this isn't known, so Candela can't reset \
    it: choose a value instead";

/// The auto-off times offered, in minutes (1.3: Open Link Hub's list for the XT).
pub(super) const AUTO_OFF_MINUTES: [u32; 6] = [1, 5, 10, 15, 30, 60];
const OFF: &str = "Off";

/// The XT's settings as last read; `None` where not read, or while the headset
/// is away (7.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Settings {
    pub sidetone: Option<bool>,
    /// Property 47: 0 to 1000.
    pub level: Option<u32>,
    pub auto_off: Option<bool>,
    /// Property 0E: milliseconds.
    pub time: Option<u32>,
}

impl Settings {
    /// Takes property `property`'s value as read.
    pub fn take(&mut self, property: u8, value: u32) {
        match property {
            SIDETONE => self.sidetone = Some(value == 1),
            SIDETONE_LEVEL => self.level = Some(value),
            AUTO_OFF => self.auto_off = Some(value == 1),
            AUTO_OFF_TIME => self.time = Some(value),
            _ => {}
        }
    }

    /// The value property `property` has here, as written.
    pub fn value(&self, property: u8) -> Option<u32> {
        match property {
            SIDETONE => self.sidetone.map(u32::from),
            SIDETONE_LEVEL => self.level,
            AUTO_OFF => self.auto_off.map(u32::from),
            AUTO_OFF_TIME => self.time,
            _ => None,
        }
    }
}

/// One change the user made (7.5 step 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    /// 46: on (1) or off (0), the XT's meaning (4.2).
    Sidetone(bool),
    /// 47: 0 to 1000.
    Level(u32),
    /// 0D off; or 0D on and 0E this many milliseconds.
    AutoOff(Option<u32>),
}

impl Change {
    /// The properties it sets and their values, in order (7.5 step 3). The
    /// sidetone switch and its level are two options, so a new level doesn't
    /// switch sidetone on; switching it on also writes the level, in [`writes`].
    pub fn sets(self) -> Vec<(u8, u32)> {
        match self {
            Change::Sidetone(on) => vec![(SIDETONE, u32::from(on))],
            Change::Level(level) => vec![(SIDETONE_LEVEL, level)],
            Change::AutoOff(None) => vec![(AUTO_OFF, 0)],
            Change::AutoOff(Some(ms)) => vec![(AUTO_OFF, 1), (AUTO_OFF_TIME, ms)],
        }
    }

    /// Whether the headset already has it, as last read.
    pub fn shown(self, s: &Settings) -> bool {
        self.sets()
            .iter()
            .all(|&(property, value)| s.value(property) == Some(value))
    }

    /// Whether `other` changes the same setting.
    pub fn same_setting(self, other: Change) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }

    /// `s` with this change made.
    pub fn apply(self, s: &mut Settings) {
        for (property, value) in self.sets() {
            s.take(property, value);
        }
    }
}

/// What `changes` write, in 7.5 step 3's order (the sidetone switch, its level,
/// the auto-off switch, its time), one write per property with the value asked
/// last. Sidetone on is "46 = 1, then 47 = level × 10" there: the level the
/// options show (`shown`, the user's own if they changed it too) follows the
/// switch, when it is known.
pub(super) fn writes(changes: &[Change], shown: &Settings) -> Vec<(u8, u32)> {
    let mut asked = Vec::new();
    for &change in changes {
        asked.extend(change.sets());
        if change == Change::Sidetone(true)
            && let Some(level) = shown.level
        {
            asked.push((SIDETONE_LEVEL, level));
        }
    }
    XT_SETTINGS
        .iter()
        .filter_map(|&p| asked.iter().rev().find(|&&(q, _)| q == p).copied())
        .collect()
}

/// Step 4's error (7.5): what the headset reads back (`read`) otherwise than
/// `writes` wrote; `None` when it has them all.
pub(super) fn read_back_error(writes: &[(u8, u32)], read: &Settings) -> Option<String> {
    let differ: Vec<String> = writes
        .iter()
        .filter(|&&(property, value)| read.value(property) != Some(value))
        .map(|&(property, value)| {
            let got = read
                .value(property)
                .map_or_else(|| "nothing".to_string(), |v| setting_text(property, v));
            format!(
                "Candela wrote {}, but the headset reads back {got}",
                setting_text(property, value)
            )
        })
        .collect();
    (!differ.is_empty()).then(|| format!("{}; its settings show what it has", differ.join("; ")))
}

/// How a written setting reads in a message, such as "sidetone level 50 %".
fn setting_text(property: u8, value: u32) -> String {
    let switch = |v: u32| match v {
        0 => "off".to_string(),
        1 => "on".to_string(),
        v => v.to_string(),
    };
    match property {
        SIDETONE => format!("sidetone {}", switch(value)),
        SIDETONE_LEVEL => format!("sidetone level {} %", f64::from(value) / 10.0),
        AUTO_OFF => format!("auto-off {}", switch(value)),
        _ => format!(
            "auto-off after {}",
            auto_off_label(Some(true), Some(value)).unwrap_or_default()
        ),
    }
}

/// The label of an auto-off time.
fn minutes(m: u32) -> String {
    if m == 1 {
        "1 minute".into()
    } else {
        format!("{m} minutes")
    }
}

/// How the auto-off choice shows switch `on` with time `ms`.
fn auto_off_label(on: Option<bool>, ms: Option<u32>) -> Option<String> {
    match on? {
        false => Some(OFF.into()),
        true => {
            let ms = ms?;
            Some(if ms % MINUTE_MS == 0 {
                minutes(ms / MINUTE_MS)
            } else {
                format!("{:.1} minutes", f64::from(ms) / f64::from(MINUTE_MS))
            })
        }
    }
}

/// The auto-off a label chooses: off, or that many milliseconds, for whole minutes
/// from 1 to 90 (the gate's limit, 4.2).
fn auto_off_of(label: &str) -> Option<Option<u32>> {
    if label == OFF {
        return Some(None);
    }
    let n: u32 = label
        .strip_suffix(" minutes")
        .or_else(|| label.strip_suffix(" minute"))?
        .parse()
        .ok()?;
    (1..=AUTO_OFF_MAX)
        .contains(&n)
        .then_some(Some(n * MINUTE_MS))
}

/// The XT's settings as options of its Headset menu (`on_device`), showing `s`;
/// every value is null while the headset is away (`s` empty). The time the
/// headset has is added to the auto-off list when it isn't one of its own
/// (10.1). No source gives the headset's own defaults (headsets question 14), so
/// each option's default is the value it shows: the website offers no reset,
/// and a reset changes nothing.
pub(super) fn settings_options(s: &Settings) -> Vec<DeviceOption> {
    let audio = |o: DeviceOption, value: Option<Value>| {
        let mut o = o.in_group(OPTION_GROUP_AUDIO).on_device(value);
        o.default = o.value.clone();
        o
    };
    let mut choices: Vec<String> = std::iter::once(OFF.to_string())
        .chain(AUTO_OFF_MINUTES.iter().map(|&m| minutes(m)))
        .collect();
    let current = auto_off_label(s.auto_off, s.time);
    if let Some(c) = &current
        && !choices.contains(c)
    {
        choices.push(c.clone());
    }
    let choices: Vec<&str> = choices.iter().map(String::as_str).collect();
    vec![
        audio(
            DeviceOption::boolean(
                OPT_SIDETONE,
                "Sidetone",
                "Lets you hear your own voice in the headset. The headset keeps this setting; \
                 Candela changes it only when you do.",
                false,
                false,
            ),
            s.sidetone.map(Value::from),
        ),
        audio(
            DeviceOption::number(
                OPT_SIDETONE_LEVEL,
                "Sidetone level",
                "How loud your own voice is in the headset. The headset keeps it; Candela sends \
                 it once you let go of the slider.",
                (0.0, 100.0, 1.0),
                "%",
                0.0,
                0.0,
            ),
            s.level.map(|l| json!(f64::from(l) / 10.0)),
        ),
        audio(
            DeviceOption::choice(
                OPT_AUTO_OFF,
                "Turn off when idle",
                "How long the headset waits, unused, before it switches itself off. The headset \
                 keeps this setting.",
                &choices,
                OFF,
                OFF,
            ),
            current.map(Value::from),
        ),
    ]
}

/// The change `value` makes to setting `key`, given the settings `s` as the
/// options show them; `None` when it changes nothing.
pub(super) fn change_of(key: &str, value: &Value, s: &Settings) -> DeviceResult<Option<Change>> {
    if value.is_null() {
        return Err(DeviceError::Unsupported(NO_DEFAULT.into()));
    }
    let option = settings_options(s)
        .into_iter()
        .find(|o| o.key == key)
        .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
    let value = option.check(value)?;
    let change = match key {
        OPT_SIDETONE => Change::Sidetone(value.as_bool().unwrap_or(false)),
        OPT_SIDETONE_LEVEL => {
            // Whole percent, sent times 10 (1.3).
            let percent = value.as_f64().unwrap_or(0.0).round() as u32;
            Change::Level(percent.min(100) * 10)
        }
        _ => {
            let label = value.as_str().unwrap_or_default();
            if Some(label) == auto_off_label(s.auto_off, s.time).as_deref() {
                return Ok(None);
            }
            match auto_off_of(label) {
                Some(auto_off) => Change::AutoOff(auto_off),
                None => {
                    return Err(DeviceError::Unsupported(format!(
                        "invalid value {value} for {key}"
                    )));
                }
            }
        }
    };
    Ok((!change.shown(s)).then_some(change))
}

// ---- Status sensors (10.2) ----

/// "Microphone muted": 1 muted, 0 live.
pub(super) fn muted_reading(id: &str, hardware: &str, muted: bool) -> SensorReading {
    SensorReading::new(
        format!("{id}/microphone_muted"),
        hardware,
        SensorKind::Other,
        "Microphone muted",
        if muted { 1.0 } else { 0.0 },
    )
}

/// "Microphone boom": 1 up, 0 down.
pub(super) fn boom_reading(id: &str, hardware: &str, up: bool) -> SensorReading {
    SensorReading::new(
        format!("{id}/microphone_boom"),
        hardware,
        SensorKind::Other,
        "Microphone boom",
        if up { 1.0 } else { 0.0 },
    )
}

//! The standard USB Audio controls of headsets (sidetone, mic level and mute,
//! automatic mic gain) as device options.
//!
//! A USB headset's sound is a chain of units (the USB Audio Class): feature units
//! carry mute, volume and automatic gain control, and the sidetone is the mic
//! mixed into the headphones, through a feature unit or a mixer input on that
//! path. The operating system makes them controls any program may set, with no
//! vendor protocol: class requests reach no firmware, pairing or save command.
//!
//! - **Windows**: Core Audio's DeviceTopology (`topology.rs`). From each
//!   endpoint's connector the walk goes through the device's parts (from the
//!   headphones towards the stream and the mic, from the mic towards the PC) and
//!   collects those that answer `IAudioVolumeLevel`, `IAudioMute` and
//!   `IAudioAutoGainControl`, with their names and types.
//! - **Linux**: the ALSA control interface of the card behind the USB device
//!   (`alsa.rs`): its mixer controls, matched by name and type.
//!
//! What a control is for ([`Role`]): a level or mute on a playback path that is
//! named for the sidetone or the mic, or that only the mic feeds (it mixes the mic
//! into the headphones), is the sidetone; on a capture path the level, mute and
//! automatic gain are the mic's. The playback endpoint's own volume and mute,
//! which the system shows already, are left alone, and so are, on Windows, the mic
//! endpoint's level and mute: they are the headset's own where it has them, and
//! the Audio page sets them ([`OFFERED`]).
//!
//! Only a device that says it is a headset gets a device of its own
//! ([`Function::is_headset`]): one of its terminals is of the type Headset. A
//! brand driver's headset gets the controls its driver has no setting of its own
//! for ([`roles_beside`]).
//!
//! [`HeadsetControls`] makes one headset's controls plain device options (in
//! [`candela_core::OPTION_GROUP_AUDIO`]) and is the only thing that writes: a
//! value the user sets (clamped to the control's range and step), and when the
//! device starts, the values the user set before (the service saves only those).
//! It writes nothing a control has already, and nothing at all while the device
//! isn't started (turned off, paused). `refresh` reads them again: Windows'
//! Levels tab and alsamixer change them too. No other write of any kind: no
//! kernel-streaming property, format, enhancement, spatial sound or default
//! device.
//!
//! [`UsbHeadset`] is the device of a USB headset no brand driver has, and
//! [`WithControls`] adds the controls to a brand driver's headset; [`matching`]
//! tells which sound belongs to a HID device (see [`Link`]).

mod device;
mod link;

#[cfg(any(target_os = "linux", test))]
mod alsa;
#[cfg(windows)]
mod topology;
#[cfg(any(windows, test))]
mod walk;

pub use device::{DRIVER, UsbHeadset, WithControls, roles_beside};
pub use link::{Link, matching};

use candela_core::{DeviceError, DeviceOption, DeviceResult, OPTION_GROUP_AUDIO};

/// Which way sound goes through a control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// To the headphones.
    Playback,
    /// From the mic.
    Capture,
}

/// What feeds a part on a playback path, as Windows' topology shows it (unknown
/// on Linux, whose controls come without their path).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Feed {
    #[default]
    Unknown,
    /// Only what the PC plays: the endpoint's own volume.
    Stream,
    /// Only an input (the mic): it mixes that into the headphones.
    Input,
    /// Both: it comes after they are mixed.
    Both,
}

/// A level's range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Range {
    /// Decibels from `min` to `max` in steps of `step` (Windows' parts).
    Db { min: f64, max: f64, step: f64 },
    /// Raw steps from `min` to `max`, `step` apart (ALSA's integer controls), with
    /// the decibels at `min` and at `max` when the device states them (linear in
    /// between).
    Steps { min: i64, max: i64, step: i64, db: Option<(f64, f64)> },
}

/// What a control does, as the system describes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A level (`IAudioVolumeLevel`; an ALSA "Volume").
    Level(Range),
    /// A mute: on is silent (`IAudioMute`).
    Mute,
    /// ALSA's "Switch": on lets the sound through, a mute the other way round.
    Switch,
    /// Automatic gain control: on is on (`IAudioAutoGainControl`; ALSA's "Auto
    /// Gain Control").
    Agc,
}

/// A control's value: a level in its range's own units (decibels for
/// [`Range::Db`], raw steps for [`Range::Steps`]), or on and off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reading {
    Level(f64),
    On(bool),
}

/// One control as the system lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    /// The system's id for it, which finds it again to read or write it while the
    /// device stays plugged in.
    pub id: String,
    /// The endpoint (Windows) or sound card (Linux) it was found on.
    pub endpoint: String,
    pub flow: Flow,
    /// Its name as the device gives it ("Sidetone", "Microphone"; on Linux
    /// "Sidetone Playback Volume").
    pub name: String,
    /// What the system calls the part ("Volume", "Mute", "AGC"; on Linux
    /// "integer" or "boolean"), for the log.
    pub part: String,
    pub kind: Kind,
    /// What feeds it, on a playback path.
    pub feed: Feed,
    /// Its value now; `None` when it couldn't be read.
    pub value: Option<Reading>,
}

/// One USB audio device (a headset, its dongle or base station) and its controls.
#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    /// The USB device it belongs to.
    pub link: Link,
    /// What stays the same for it across restarts and ports, for its device id:
    /// on Windows the container id (which follows the serial number where the
    /// device has one, else its port); on Linux the serial number where it has one,
    /// else the USB port (`0000:00:14.0-4.2`).
    pub key: String,
    /// Its name, from its endpoints (Windows) or its USB product string or sound
    /// card (Linux).
    pub name: String,
    /// USB vendor and product ids, when the system tells them.
    pub ids: Option<(u16, u16)>,
    /// Its serial number, when it has one.
    pub serial: Option<String>,
    /// Where it is, as Candela's devices say it (`DeviceInfo::location`), so the
    /// Audio page finds its sound: on Windows the device path with its USB ids, on
    /// Linux `usb:<vid>:<pid>:<bus>-<ports>`.
    pub place: String,
    /// The device itself says it is a headset: one of its terminals is of the
    /// USB Audio Class' type Headset (0x0402), which Windows shows as an endpoint
    /// of the form factor Headset. A webcam's or a desk microphone, a speakerphone,
    /// an audio interface or a sound card with jacks says otherwise.
    pub headset: bool,
    /// It has a playback endpoint (headphones) and a capture endpoint (a mic).
    pub playback: bool,
    pub capture: bool,
    /// Its controls; empty when only looked for ([`System::find`]).
    pub controls: Vec<Control>,
}

impl Function {
    /// Whether it has a control of `roles` that Candela shows.
    pub fn has_controls(&self, roles: &[Role]) -> bool {
        !entries(self, roles).is_empty()
    }

    /// Whether it is a headset of its own word: it says so, and has headphones and
    /// a mic. Only these get a [`UsbHeadset`] of their own.
    pub fn is_headset(&self) -> bool {
        self.headset && self.playback && self.capture
    }
}

/// The USB Audio Class' terminal types that say "headset", from either side: a
/// headset (bidirectional, 0x0402). Handsets, speakerphones, microphones,
/// headphones on their own and line jacks don't.
pub const HEADSET_TERMINALS: &[u16] = &[0x0402];

/// The operating system's side: lists the USB audio devices with their controls,
/// and reads and writes one control. Windows: Core Audio's DeviceTopology; Linux:
/// ALSA's control interface. Tests use a stand-in.
pub trait System: Send {
    /// The USB audio devices there are, without their controls: what the system
    /// tells without opening anything (Windows: the endpoints' properties; Linux:
    /// sysfs), for the "Found…" note of a PC without the module. Sound that isn't on
    /// USB (onboard, HDMI, Bluetooth) is left out.
    fn find(&mut self) -> Result<Vec<Function>, String>;
    /// The same with their controls and values now (Windows walks each one's
    /// topology, Linux opens its card's control device to read). Reads only.
    fn list(&mut self) -> Result<Vec<Function>, String>;
    /// One control's value now, found by its [`Control::id`].
    fn read(&mut self, id: &str) -> Result<Reading, String>;
    /// Sets one control, found by its [`Control::id`], to `value` (in its own units).
    fn write(&mut self, id: &str, value: Reading) -> Result<(), String>;
    /// The USB device a HID interface belongs to (`path`, as hidapi lists it), from
    /// the system's device tree. Reads only; nothing is opened.
    fn link_of_hid(&mut self, path: &str) -> Option<Link>;
}

/// This system's controls: Windows' DeviceTopology, or Linux's ALSA control
/// interface; `None` elsewhere.
pub fn native() -> Option<Box<dyn System>> {
    #[cfg(windows)]
    {
        Some(Box::new(topology::Topology))
    }
    #[cfg(target_os = "linux")]
    {
        Some(Box::new(alsa::Alsa))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

/// What a control is for: the options a headset shows. The labels are the ones
/// the brand drivers use for the same settings, so the website has their words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Whether you hear your own voice: a mute or switch on the sidetone's path.
    Sidetone,
    /// How loud you hear it.
    SidetoneLevel,
    MicLevel,
    MicMute,
    /// The headset's own automatic gain control on the mic.
    MicAgc,
}

/// The roles this system's Candela offers. On Windows a capture endpoint's
/// volume and mute are the headset's own mic level and mute where it has them,
/// and the Audio page sets those already (its level, hold to talk, "Set up by
/// measuring"): offered twice, the two would undo each other, so they are left to
/// it. Elsewhere Candela has no other setting for them.
#[cfg(windows)]
pub const OFFERED: &[Role] = &[Role::Sidetone, Role::SidetoneLevel, Role::MicAgc];
#[cfg(not(windows))]
pub const OFFERED: &[Role] = &Role::ALL;

impl Role {
    /// In the order the options show.
    pub const ALL: [Role; 5] = [Role::Sidetone, Role::SidetoneLevel, Role::MicLevel, Role::MicMute, Role::MicAgc];

    /// The option's key. `uac_` (USB Audio Class) keeps them apart from a brand
    /// driver's own options.
    pub fn key(self) -> &'static str {
        match self {
            Role::Sidetone => "uac_sidetone",
            Role::SidetoneLevel => "uac_sidetone_level",
            Role::MicLevel => "uac_mic_level",
            Role::MicMute => "uac_mic_mute",
            Role::MicAgc => "uac_mic_agc",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Role::Sidetone => "Sidetone",
            Role::SidetoneLevel => "Sidetone level",
            Role::MicLevel => "Microphone level",
            Role::MicMute => "Microphone muted",
            Role::MicAgc => "Automatic gain",
        }
    }

    fn help(self) -> &'static str {
        match self {
            Role::Sidetone => "Plays your microphone in the headset, so you hear your own voice.",
            Role::SidetoneLevel => "How much of your own voice you hear in the headset.",
            Role::MicLevel => "The microphone's level in the headset, before the PC gets its sound.",
            Role::MicMute => "Mutes the microphone in the headset itself, so no program hears it.",
            Role::MicAgc => "The headset evens out how loud your voice is by itself. Turn it off when this microphone has Auto volume in its effects on the Audio page: the two work against each other.",
        }
    }

    /// What a control is for, if Candela shows it: on a playback path a level or
    /// mute named for the sidetone or the mic, or one that only the mic feeds (it
    /// mixes the mic into the headphones); on a capture path the level (not a
    /// boost), mute and automatic gain.
    pub fn of(c: &Control) -> Option<Role> {
        let words = words(&c.name);
        let has = |w: &str| words.iter().any(|x| x == w);
        match c.flow {
            Flow::Playback => {
                let named = has("sidetone") || (has("side") && has("tone")) || has("mic") || has("microphone");
                if !named && c.feed != Feed::Input {
                    return None;
                }
                // A part the PC's own sound also passes through is the headphones'
                // volume, whatever its name.
                if matches!(c.feed, Feed::Stream | Feed::Both) {
                    return None;
                }
                match c.kind {
                    Kind::Level(_) => Some(Role::SidetoneLevel),
                    Kind::Mute | Kind::Switch => Some(Role::Sidetone),
                    Kind::Agc => None,
                }
            }
            Flow::Capture => match c.kind {
                Kind::Level(_) if has("boost") => None,
                Kind::Level(_) => Some(Role::MicLevel),
                Kind::Mute | Kind::Switch => Some(Role::MicMute),
                Kind::Agc => Some(Role::MicAgc),
            },
        }
    }

    /// The roles a brand driver's own option already covers, by its key
    /// (`sidetone`, `sidetone_level`, `sidetone_on_ear`, `microphone_level`,
    /// `mic_mute`, ...): its sidetone covers both of the sidetone's, its mic mute
    /// the mute. A light that shows the mute (`mute_light`) covers nothing.
    pub fn covered_by(key: &str) -> &'static [Role] {
        let w = words(key);
        let has = |x: &str| w.iter().any(|y| y == x);
        let mic = has("mic") || has("microphone");
        if has("sidetone") || (has("side") && has("tone")) {
            &[Role::Sidetone, Role::SidetoneLevel]
        } else if has("agc") || (has("auto") && has("gain")) {
            &[Role::MicAgc]
        } else if mic && (has("mute") || has("muted")) {
            &[Role::MicMute]
        } else if mic && (has("level") || has("gain") || has("volume")) {
            &[Role::MicLevel]
        } else {
            &[]
        }
    }

    fn order(self) -> usize {
        Role::ALL.iter().position(|r| *r == self).unwrap_or(Role::ALL.len())
    }
}

/// A name's words, lower case ("Mic Capture Volume" → mic, capture, volume).
fn words(name: &str) -> Vec<String> {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

/// Rounds a shown value (to a thousandth), so steps add up without float dust.
fn tidy(x: f64) -> f64 {
    let r = (x * 1000.0).round() / 1000.0;
    if r == 0.0 { 0.0 } else { r }
}

impl Range {
    /// The range as it can be used: ends in order, a step above zero that fits in
    /// it. `None` when it doesn't move (both ends the same) or isn't a number.
    pub fn usable(self) -> Option<Range> {
        match self {
            Range::Db { min, max, step } => {
                if !(min.is_finite() && max.is_finite()) || min == max {
                    return None;
                }
                let (min, max) = if min < max { (min, max) } else { (max, min) };
                let span = max - min;
                let step = if step.is_finite() && step > 0.0 { step.min(span) } else { span / 100.0 };
                Some(Range::Db { min, max, step })
            }
            Range::Steps { min, max, step, db } => {
                if min == max {
                    return None;
                }
                let (min, max) = if min < max { (min, max) } else { (max, min) };
                let span = max.saturating_sub(min);
                let step = step.clamp(1, span.max(1));
                // Decibels that don't rise with the steps, or aren't numbers, are left out.
                let db = db.filter(|(lo, hi)| lo.is_finite() && hi.is_finite() && lo < hi);
                Some(Range::Steps { min, max, step, db })
            }
        }
    }

    /// The option's range, step and unit: decibels where the device states them,
    /// else percent of the raw range.
    pub fn shown(self) -> (f64, f64, f64, &'static str) {
        match self {
            Range::Db { min, max, step } => (tidy(min), tidy(max), step, "dB"),
            Range::Steps { min, max, step, db: Some((lo, hi)) } => {
                let steps = ((max - min) / step).max(1) as f64;
                (tidy(lo), tidy(hi), (hi - lo) / steps, "dB")
            }
            Range::Steps { min, max, step, db: None } => (0.0, 100.0, 100.0 * step as f64 / (max - min) as f64, "%"),
        }
    }

    /// A raw level (decibels or steps) as the option shows it.
    pub fn to_shown(self, raw: f64) -> f64 {
        match self {
            Range::Db { .. } => tidy(raw),
            Range::Steps { min, max, db, .. } => {
                let at = (raw - min as f64) / (max - min) as f64;
                match db {
                    Some((lo, hi)) => tidy(lo + at * (hi - lo)),
                    None => tidy(at * 100.0),
                }
            }
        }
    }

    /// A value as the option shows it, as the raw level to set: clamped to the
    /// range and put on the nearest step the control has.
    pub fn to_raw(self, shown: f64) -> f64 {
        match self {
            Range::Db { min, max, step } => {
                let last = ((max - min) / step + 1e-9).floor();
                let k = ((shown.clamp(min, max) - min) / step).round().clamp(0.0, last);
                tidy(min + k * step)
            }
            Range::Steps { min, max, step, db } => {
                let at = match db {
                    Some((lo, hi)) => (shown - lo) / (hi - lo),
                    None => shown / 100.0,
                };
                let at = if at.is_finite() { at.clamp(0.0, 1.0) } else { 0.0 };
                let last = (max - min) / step;
                let k = ((at * (max - min) as f64) / step as f64).round() as i64;
                (min + k.clamp(0, last) * step) as f64
            }
        }
    }

    /// How close two raw levels may be and still count as the same.
    fn tolerance(self) -> f64 {
        match self {
            Range::Db { step, .. } => (step / 2.0).max(0.001),
            Range::Steps { .. } => 0.5,
        }
    }
}

/// A flag as the option shows it, from the control's (and back: it is the same
/// both ways). Windows' mutes and the automatic gain are on when on; ALSA's
/// switches are on while sound passes. "Sidetone" is on while you hear yourself,
/// "Microphone muted" while the mic is silent.
fn shown_flag(role: Role, kind: Kind, on: bool) -> bool {
    let muted = match kind {
        Kind::Switch => !on,
        Kind::Agc => return on,
        Kind::Mute | Kind::Level(_) => on,
    };
    if role == Role::Sidetone { !muted } else { muted }
}

/// Whether a control already has `want`.
fn same(kind: Kind, now: Reading, want: Reading) -> bool {
    match (kind, now, want) {
        (Kind::Level(range), Reading::Level(a), Reading::Level(b)) => (a - b).abs() < range.tolerance(),
        (_, Reading::On(a), Reading::On(b)) => a == b,
        _ => false,
    }
}

/// One option and the control behind it.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    role: Role,
    control: Control,
    /// What it reads now (the last look, or what Candela wrote).
    now: Option<Reading>,
    /// What it read when Candela found it: the option's default, which Reset puts
    /// back.
    found: Option<Reading>,
    /// What the user set while the device wasn't started: written when it starts.
    pending: Option<Reading>,
    /// It was missing from the last look (unplugged).
    gone: bool,
}

/// The options a device's controls make for `roles`: the first control of each
/// role, levels only with a range that moves.
fn entries(f: &Function, roles: &[Role]) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for c in &f.controls {
        let Some(role) = Role::of(c).filter(|r| roles.contains(r)) else { continue };
        if out.iter().any(|e| e.role == role) {
            continue;
        }
        let mut control = c.clone();
        if let Kind::Level(range) = c.kind {
            let Some(range) = range.usable() else { continue };
            control.kind = Kind::Level(range);
        }
        out.push(Entry { role, control, now: c.value, found: c.value, pending: None, gone: false });
    }
    out.sort_by_key(|e| e.role.order());
    out
}

/// One headset's standard controls as device options, kept up to date. See the
/// module documentation for what it writes, and when.
pub struct HeadsetControls {
    system: Box<dyn System>,
    link: Link,
    /// The headset's name, for the log.
    name: String,
    /// The roles it may show.
    roles: Vec<Role>,
    entries: Vec<Entry>,
    started: bool,
}

impl HeadsetControls {
    /// The options of `function`'s controls for `roles` ([`OFFERED`], less what a
    /// brand driver has of its own), reached through `system`; `None` when it has
    /// none Candela shows.
    pub fn new(system: Box<dyn System>, function: &Function, roles: &[Role]) -> Option<Self> {
        let entries = entries(function, roles);
        if entries.is_empty() {
            return None;
        }
        for e in &entries {
            let c = &e.control;
            tracing::debug!(
                "{:?}: {:?} is {:?} {:?} ({:?}, {:?}, {:?}) on {:?}",
                function.name,
                e.role.label(),
                c.flow,
                c.name,
                c.part,
                c.kind,
                c.feed,
                c.endpoint
            );
        }
        Some(Self {
            system,
            link: function.link.clone(),
            name: function.name.clone(),
            roles: roles.to_vec(),
            entries,
            started: false,
        })
    }

    /// Whether `key` is one of these options.
    pub fn has(&self, key: &str) -> bool {
        self.entries.iter().any(|e| e.role.key() == key)
    }

    /// The options, in the order of [`Role::ALL`]; a control missing from the last
    /// look is left out until it is back.
    pub fn options(&self) -> Vec<DeviceOption> {
        self.entries.iter().filter(|e| !e.gone).map(option).collect()
    }

    /// Sets one option: clamped to the control's range and step, written at once
    /// while the device is started, else when it starts.
    pub fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let i = self
            .entries
            .iter()
            .position(|e| e.role.key() == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let e = &self.entries[i];
        let checked = option(e).check(value)?;
        let want = match e.control.kind {
            Kind::Level(range) => Reading::Level(range.to_raw(checked.as_f64().unwrap_or_default())),
            kind => Reading::On(shown_flag(e.role, kind, checked.as_bool().unwrap_or_default())),
        };
        if !self.started {
            self.entries[i].pending = Some(want);
            return Ok(());
        }
        if e.gone {
            return Err(DeviceError::Io(format!(
                "{:?}: the headset's control isn't there now (is it plugged in?)",
                e.role.label()
            )));
        }
        self.write(i, want)
    }

    /// The device starts: the values the user set (saved, or set while it wasn't
    /// started) go to the headset now. A control that fails keeps what it has; the
    /// next start tries again.
    pub fn start(&mut self) {
        self.started = true;
        for i in 0..self.entries.len() {
            let Some(want) = self.entries[i].pending.take() else { continue };
            if let Err(e) = self.write(i, want) {
                tracing::warn!("{:?}: {e}", self.name);
            }
        }
    }

    /// The device stops: nothing is written until it starts again.
    pub fn stop(&mut self) {
        self.started = false;
    }

    /// Reads every control again (also new ones, and ones that came back). `Err`
    /// when the headset isn't there any more, or the controls couldn't be listed.
    pub fn refresh(&mut self) -> Result<(), String> {
        let functions = self.system.list()?;
        let Some(function) = functions.iter().find(|f| f.link == self.link) else {
            for e in &mut self.entries {
                e.gone = true;
            }
            return Err(format!("{:?} isn't there now (unplugged?)", self.name));
        };
        let mut next = entries(function, &self.roles);
        // What Candela knows of each control stays: what it read first (the
        // default) and a value waiting for the start.
        for n in &mut next {
            if let Some(old) = self.entries.iter().find(|e| e.role == n.role) {
                n.found = old.found.or(n.found);
                n.pending = old.pending;
            }
        }
        for old in &self.entries {
            if !next.iter().any(|n| n.role == old.role) {
                next.push(Entry { gone: true, ..old.clone() });
            }
        }
        next.sort_by_key(|e| e.role.order());
        self.entries = next;
        Ok(())
    }

    /// Writes `want` to entry `i`, unless the control has it already (read first:
    /// Windows' Levels tab may have changed it), and keeps what it reads after.
    fn write(&mut self, i: usize, want: Reading) -> DeviceResult<()> {
        let e = &mut self.entries[i];
        let label = e.role.label();
        match self.system.read(&e.control.id) {
            Ok(now) if same(e.control.kind, now, want) => {
                e.now = Some(now);
                e.gone = false;
                tracing::debug!("{:?}: {label:?} is already {now:?}", self.name);
                return Ok(());
            }
            Ok(_) => {}
            Err(err) => tracing::debug!("{:?}: reading {label:?}: {err}", self.name),
        }
        self.system
            .write(&e.control.id, want)
            .map_err(|err| DeviceError::Io(format!("{label:?}: {err}")))?;
        tracing::debug!("{:?}: {label:?} set to {want:?}", self.name);
        e.now = Some(self.system.read(&e.control.id).unwrap_or(want));
        e.gone = false;
        Ok(())
    }
}

/// The device option of one entry: its value is the one waiting for the start,
/// else the one it reads now; its default the one it read when found.
fn option(e: &Entry) -> DeviceOption {
    let role = e.role;
    let value = e.pending.or(e.now).or(e.found);
    let default = e.found.or(e.now);
    let o = match e.control.kind {
        Kind::Level(range) => {
            let (min, max, step, unit) = range.shown();
            let level = |r: Option<Reading>| match r {
                Some(Reading::Level(raw)) => Some(range.to_shown(raw)),
                _ => None,
            };
            let value = level(value).unwrap_or(min);
            let default = level(default).unwrap_or(value);
            DeviceOption::number(role.key(), role.label(), role.help(), (min, max, step), unit, value, default)
        }
        kind => {
            let flag = |r: Option<Reading>| match r {
                Some(Reading::On(on)) => Some(shown_flag(role, kind, on)),
                _ => None,
            };
            let value = flag(value).unwrap_or(false);
            let default = flag(default).unwrap_or(value);
            DeviceOption::boolean(role.key(), role.label(), role.help(), value, default)
        }
    };
    o.in_group(OPTION_GROUP_AUDIO)
}

#[doc(hidden)]
pub mod testing;

#[cfg(test)]
mod tests;
